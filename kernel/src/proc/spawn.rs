//! Process creation and the startup protocol.
//!
//! The main thread starts at the ELF entry with `x0` pointing to a `yarixos_abi::StartupInfo`
//! placed at the top of its stack, followed by the handle array and the argument blob:
//!
//! ```text
//! stack top ->  [args blob (NUL separated)] [handles: u32 * n] [StartupInfo]  <- x0
//!               sp = x0 rounded down to 16, stack grows down from there
//! ```

use alloc::sync::Arc;
use alloc::vec::Vec;

use yarixos_abi::{STARTUP_MAGIC, STARTUP_VERSION, StartupInfo, fs as vfs, limits, vm as prot};

use super::Process;
use super::elf;
use super::usercopy::{bytes_of, slice_bytes};
use crate::fs;
use crate::object::vmo::Vmo;
use crate::object::{Error, HandleEntry, KResult};

pub struct Request<'a> {
    /// Absolute path of the executable.
    pub path: &'a str,
    /// NUL-separated arguments.
    pub args: &'a [u8],
    /// Handles moved into the child, in order.
    pub handles: Vec<HandleEntry>,
    /// Process name (default: last path component).
    pub name: Option<&'a [u8]>,
    pub parent: u64,
    pub linux: bool,
    pub cpu: Option<usize>,
}

pub fn spawn(req: Request) -> KResult<Arc<Process>> {
    launch(req, Default::default(), None)
}

pub(crate) fn launch(req: Request, policy: crate::sandbox::Policy, group: Option<u64>) -> KResult<Arc<Process>> {
    let cpu = req.cpu;
    let flags = policy.bits();
    let (process, pc, sp, arg) = prepare_policy(req, None, policy, None)?;
    if flags != 0 {
        use core::sync::atomic::Ordering::Relaxed;

        process.auth.store(0, Relaxed);
        process.session_diagnostics.store(false, Relaxed);
        process.w16_diagnostics.store(false, Relaxed);
        process.module_updater.store(false, Relaxed);
    }
    if let Some(group) = group {
        process.set_group(group)?;
    }
    process.create_thread(pc, sp, arg, cpu)?;
    Ok(process)
}

pub(crate) fn prepare(req: Request, env: Option<&[u8]>) -> KResult<(Arc<Process>,u64,u64,u64)> {
    let pid = req.parent;
    prepare_policy(req,env,Default::default(),Some(pid))
}

fn prepare_policy(req:Request,env:Option<&[u8]>,policy:crate::sandbox::Policy, exec_pid:Option<u64>)->KResult<(Arc<Process>,u64,u64,u64)> {
    if req.args.len() > limits::ARGS_MAX || req.handles.len() > limits::SPAWN_HANDLES_MAX {
        return Err(Error::INVALID);
    }
    // Kept open while loading: replacing or deleting the file meanwhile does not free it.
    if req.linux {
        crate::bootlog::append(alloc::format!("linuxrun launch {:?} parent={}\n", req.path, req.parent).as_bytes());
    }
    let node = fs::OpenNode::new(req.path)?;
    if node.kind() != vfs::KIND_FILE {
        return Err(Error::BAD_ELF);
    }
    node.check(1)?;
    let module = if crate::bootargs::has("base-system") {
        None
    } else {
        crate::modules::executable(req.path, yarix_update::Arch::Aarch64, |path, max| {
            let file = fs::OpenNode::for_module(path).ok()?;
            let len = usize::try_from(file.size()).ok()?;
            if len > max {
                return None;
            }
            let mut buf = Vec::new();
            buf.try_reserve_exact(len).ok()?;
            buf.resize(len, 0);
            (file.read_at(0, &mut buf).ok()? == len).then_some(buf)
        })
    };
    let module = if let Some(hash) = policy.digest() {
        use yarixos_crypto::hash::{Hash,Sha256};
        let data = if let Some(m)=module {m} else {
            node.check(4)?;
            let len = node.size() as usize;
            if len>yarix_update::MAX_PAYLOAD+yarix_update::ypkg::HEADER {return Err(Error::TOO_BIG)}
            let mut v = Vec::new();
            v.try_reserve_exact(len).map_err(|_|Error::NO_MEMORY)?;
            v.resize(len,0);
            let mut off=0;
            while off<len {
                let n=node.read_at(off as u64,&mut v[off..])?;
                if n==0{return Err(Error::BAD_ELF)}
                off+=n;
            }
            v
        };
        let mut data=data;
        if data.starts_with(yarix_update::ypkg::MAGIC) {
            if data.len()<=yarix_update::ypkg::HEADER{return Err(Error::BAD_ELF)}
            data.drain(..yarix_update::ypkg::HEADER);
        }
        if Sha256::digest(&data)!=hash{return Err(Error::ACCESS)}
        Some(data)
    } else {module};
    let size = module.as_ref().map_or(node.size() as usize, Vec::len);
    let default_name = req.path.rsplit('/').next().unwrap_or(req.path).as_bytes();
    let name = req.name.filter(|n| !n.is_empty()).unwrap_or(default_name);
    let p = Process::new_confined(name,req.parent,req.linux,policy)?;

    p.w16_diagnostics.store(node.zero_copy() && !req.linux && module.is_none() && req.path == "/bin/w16run", core::sync::atomic::Ordering::Release);
    p.session_diagnostics.store(node.zero_copy() && matches!(req.path,"/bin/init"|"/bin/compositor"),core::sync::atomic::Ordering::Release);
    if node.zero_copy() && !req.linux && module.is_none() {
        p.auth.store(
            match req.path {
                "/bin/su" => 1,
                "/bin/passwd" => 2,
                "/bin/sudo" => 3,
                "/bin/compositor" => 4,
                "/bin/ypkg" => 5,
                _ => 0,
            },
            core::sync::atomic::Ordering::Release,
        );
    }
    if let Some(state) = &p.linux {
        state
            .umask
            .store(crate::proc::caller_mask(), core::sync::atomic::Ordering::Release);
        *state.image_name.lock() = req.path.rsplit('/').next().unwrap_or(req.path).into();
    }
    if req.path == "/bin/update" && node.zero_copy() && matches!(crate::proc::caller_uid(), 0 | 1000) {
        static OWNER: crate::sync::SpinLock<alloc::sync::Weak<Process>> =
            crate::sync::SpinLock::new(alloc::sync::Weak::new());
        let mut owner = OWNER.lock();
        if owner.upgrade().is_some_and(|other| !other.is_terminated()) {
            return Err(Error::BUSY);
        }
        *owner = Arc::downgrade(&p);
        p.module_updater
            .store(true, core::sync::atomic::Ordering::Release);
    }
    let read = |off: usize, buf: &mut [u8]| -> KResult<()> {
        if let Some(bytes) = &module {
            buf.copy_from_slice(
                bytes
                    .get(off..off.checked_add(buf.len()).ok_or(Error::BAD_ELF)?)
                    .ok_or(Error::BAD_ELF)?,
            );
            return Ok(());
        }
        let mut done = 0;
        while done < buf.len() {
            let n = node.read_at(off.checked_add(done).ok_or(Error::BAD_ELF)? as u64,&mut buf[done..])?;
            if n == 0 { return Err(Error::BAD_ELF); }
            done += n;
        }
        Ok(())
    };
    let img = elf::Image {
        data: &read,
        size,
        // Zero-copy only: other filesystems' VMOs are copies, the loader reads instead.
        vmo: if module.is_none() && node.zero_copy() {
            node.vmo().ok().filter(|v| v.is_physical())
        } else {
            None
        },
    };
    let mut interpreter = false;
    let mut bias = 0;
    let mut phdr = 0u64;
    let mut phnum = 0;
    if req.linux {
        // A dynamically linked executable must have an interpreter loaded first.
        let mut header = [0; 64];
        read(0, &mut header)?;
        let off = u64::from_le_bytes(header[32..40].try_into().unwrap()) as usize;
        let count = u16::from_le_bytes(header[56..58].try_into().unwrap()) as usize;
        if count > 32 || u16::from_le_bytes([header[54],header[55]]) != 56 { return Err(Error::BAD_ELF); }
        bias = if header[16..18] == [3,0] { 0x40000000 } else { 0 };
        phnum = count;
        for index in 0..count {
            let mut kind = [0; 56];
            read(off.checked_add(index * 56).ok_or(Error::BAD_ELF)?, &mut kind)?;
            let field = |i:usize| u64::from_le_bytes(kind[i..i+8].try_into().unwrap());
            let ty = u32::from_le_bytes(kind[..4].try_into().unwrap());
            let phend = (off as u64).checked_add((count*56) as u64).ok_or(Error::BAD_ELF)?;
            if ty == 1 && field(8) <= off as u64 && field(8).checked_add(field(32)).is_some_and(|end| phend <= end) {
                phdr = field(16).checked_add(bias as u64).and_then(|v| v.checked_add(off as u64-field(8))).ok_or(Error::BAD_ELF)?;
            }
            if ty == 3 {
                let expected = b"/lib/ld-linux-aarch64.so.1\0";
                if interpreter || field(32) != expected.len() as u64 {return Err(Error::UNSUPPORTED);}
                let mut name=[0;27];
                read(field(8) as usize,&mut name)?;
                if name!=*expected {return Err(Error::UNSUPPORTED);}
                interpreter=true;
            }
        }
    }
    let entry = if bias != 0 { elf::load_at(&p.vm,&img,bias)? } else { elf::load(&p.vm,&img)? };
    let interp_base = 0x30000000;
    let initial_pc = if interpreter {
        let ld = fs::OpenNode::new("/linux/lib/ld-linux-aarch64.so.1")?;
        let read_ld = |off,buf:&mut [u8]| {
            if ld.read_at(off as u64,buf)? != buf.len() {return Err(Error::BAD_ELF);}
            Ok(())
        };
        let image = elf::Image {data:&read_ld,size:ld.size() as usize,vmo:None};
        elf::load_at(&p.vm,&image,interp_base)?
    } else {entry};
    if matches!(req.path,"/bin/init"|"/bin/compositor"|"/bin/terminal"|"/bin/hardware") {
        crate::bootlog::append(alloc::format!("Loaded {}{}\n",req.path,if module.is_some() {" (updated)"} else {" (base)"}).as_bytes());
    }

    // Main stack (lazily committed, guard gap below).
    let stack_size = limits::MAIN_STACK_SIZE;
    let stack = Vmo::new_anon(stack_size)?;
    let rw = prot::READ | prot::WRITE;
    let base = p.vm.map(stack.clone(), 0, stack_size, rw, rw, None, true)?;

    let mut values: Vec<u32> = Vec::with_capacity(req.handles.len());
    for h in req.handles {
        values.push(p.add_handle_entry(h)?);
    }
    let args = if req.linux && env.is_none() {
        if let Some(i)=req.args.windows(3).position(|w|w==b"\0\x1e\0") {
            let cwd=core::str::from_utf8(&req.args[i+3..]).map_err(|_|Error::INVALID)?;
            if !cwd.starts_with('/') || cwd.len()>limits::PATH_MAX || cwd.contains('\0') {return Err(Error::INVALID);}
            *p.linux.as_ref().unwrap().cwd.lock()=cwd.into();
            &req.args[..i]
        } else {req.args}
    } else {req.args};
    let argc = if args.is_empty() {
        0
    } else {
        args.split(|&b| b == 0).count() as u32
    };

    if req.linux {
        let restricted_env = p.sandbox.linux_env();
        let environment = restricted_env.as_ref().map(|v| v.as_bytes()).or(env).unwrap_or(b"DBUS_SESSION_BUS_ADDRESS=unix:abstract=yarix-session\0LD_PRELOAD=/linux/lib/libyarix-desktop.so\0LD_LIBRARY_PATH=/linux/lib\0TERM=xterm-256color\0HOME=/data/home\0SHELL=/linux/bin/sh\0PATH=/linux/bin\0");
        let env_off = stack_size - environment.len();
        stack.write(env_off,environment)?;
        let strings = env_off - args.len() - 1;
        stack.write(strings, args)?;
        let mut words = alloc::vec![argc as u64];
        let mut address = (base + strings) as u64;
        for arg in args.split(|&b| b == 0).take(argc as usize) {
            words.push(address);
            address += arg.len() as u64 + 1;
        }
        let mut entropy = [0;16];
        crate::random::fill(&mut entropy)?;
        let random_off = strings - 16;
        stack.write(random_off,&entropy)?;
        words.push(0);
        let mut at=env_off;
        for v in environment.split(|&b| b==0).filter(|v| !v.is_empty()) {words.push((base+at) as u64);at+=v.len()+1;}
        words.extend_from_slice(&[0, 7, if interpreter {interp_base as u64} else {0}, 3, phdr, 4, 56, 5, phnum as u64, 6, 4096, 9, entry as u64, 25, (base+random_off) as u64, 0, 0]);
        let bytes = slice_bytes(&words);
        let off = (random_off - bytes.len()) & !15;
        stack.write(off, bytes)?;
        let state = p.linux.as_ref().unwrap();
        for (fd, &handle) in values.iter().take(3).enumerate() {
            state.descriptors.lock().insert(fd as u64,handle);
        }
        for (i, &h) in values.iter().take(2).enumerate() {
            let e = p.handle(h)?;
            if crate::object::downcast_ref::<crate::object::channel::Channel>(&e.obj).is_some_and(|ch| ch.is_terminal())
                || crate::object::downcast_ref::<fs::console::Console>(&e.obj).is_some() {
                state.tty_io.lock()[i] = p.add_handle_entry(e)?;
            }
        }
        if values.len() == 2 {
            let stderr = p.add_handle_entry(p.handle(values[1])?)?;
            state.descriptors.lock().insert(2,stderr);
        }
        if let Some(&ctl) = values.get(3) {state.tty.lock().0 = ctl;}
        return Ok((p, initial_pc as u64, (base + off) as u64, 0));
    }
    let info_size = core::mem::size_of::<StartupInfo>();
    let handles_bytes = slice_bytes(&values);
    let total = (args.len() + handles_bytes.len() + info_size).next_multiple_of(16);
    let block_off = stack_size - total;
    let block = base + block_off;
    let handles_addr = block + info_size;
    let args_addr = handles_addr + handles_bytes.len();
    let info = StartupInfo {
        magic: STARTUP_MAGIC,
        version: STARTUP_VERSION,
        pid: exec_pid.unwrap_or_else(|| p.pid()),
        args: args_addr as u64,
        args_len: args.len() as u64,
        argc,
        handle_count: values.len() as u32,
        handles: handles_addr as u64,
        stack_base: base as u64,
        stack_size: stack_size as u64,
    };
    stack.write(block_off, bytes_of(&info))?;
    stack.write(block_off + info_size, handles_bytes)?;
    stack.write(block_off + info_size + handles_bytes.len(), args)?;

    let sp = (block as u64) & !15;
    Ok((p, entry as u64, sp, block as u64))
}
