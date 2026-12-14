//! Process creation, image replacement and child status for the ARM64 Linux ABI.
use crate::{
    object::{Error, KResult},
    proc::{
        self,
        usercopy::{copy_from_user, copy_to_user},
    },
};
use yarixos_abi::limits;

pub(super) fn fork(tf: &crate::arch::TrapFrame, a: [u64; 6]) -> KResult<u64> {
    let parent = proc::current();
    let state = parent.linux.as_ref().unwrap();
    let mut children = state.children.lock();
    if children.len() >= 256 {
        return Err(Error::LIMIT);
    }
    let child = proc::Process::new_with_abi(parent.name().as_bytes(), parent.pid(), true)?;
    let vfork = a[0] & 0x4000 != 0;
    parent.vm.fork_into(&child.vm, vfork)?;
    let cs = child.linux.as_ref().unwrap();
    let duplicate = |h| child.add_handle_entry(parent.handle(h)?);
    for (&fd, &h) in state.descriptors.lock().iter() {
        cs.descriptors.lock().insert(fd, duplicate(h)?);
    }
    *cs.epolls.lock() = state.epolls.lock().clone();
    cs.umask.store(
        state.umask.load(core::sync::atomic::Ordering::Relaxed),
        core::sync::atomic::Ordering::Relaxed,
    );
    *cs.nonblock.lock() = state.nonblock.lock().clone();
    *cs.cloexec.lock() = state.cloexec.lock().clone();
    *cs.image_name.lock() = state.image_name.lock().clone();
    *cs.cwd.lock() = state.cwd.lock().clone();
    *cs.foreground.lock() = state.foreground.lock().clone();
    *cs.termios.lock() = *state.termios.lock();
    *cs.signals.lock() = state.signals.lock().clone();
    *cs.tty_duplex.lock() = state.tty_duplex.lock().clone();
    for (i, h) in (*state.tty_io.lock()).into_iter().enumerate() {
        if h != 0 { cs.tty_io.lock()[i] = duplicate(h)?; }
    }
    let (ctl, size) = *state.tty.lock();
    *cs.tty.lock() = (if ctl != 0 { duplicate(ctl)? } else { 0 }, size);
    let mut frame = *tf;
    frame.x[0] = 0;
    if a[1] != 0 {
        frame.sp_el0 = a[1];
    }
    let tls: u64;
    // SAFETY: reads the current user's TLS register without changing machine state.
    unsafe {
        core::arch::asm!("mrs {}, tpidr_el0", out(reg) tls, options(nomem, nostack));
    }
    child.start_fork(
        frame,
        tls,
        if a[0] & 0x1000000 != 0 { a[4] } else { 0 },
        if a[0] & 0x200000 != 0 { a[4] } else { 0 },
    )?;
    let pid = child.pid();
    children.insert(pid, child.clone());
    drop(children);
    if vfork {
        // The calling thread resumes after exec detaches the shared pages or the child exits.
        crate::object::signal::wait(&[(&cs.exec_or_exit, 1)], None, proc::current_should_stop);
    }
    Ok(pid)
}

fn strings(ptr: u64) -> KResult<alloc::vec::Vec<u8>> {
    let mut result = alloc::vec::Vec::new();
    if ptr == 0 {
        return Ok(result);
    }
    for i in 0..limits::ARGS_MAX / 8 {
        let mut buf = [0; 8];
        copy_from_user(
            &mut buf,
            ptr.checked_add((8 * i) as u64).ok_or(Error::FAULT)? as usize,
        )?;
        let mut address = u64::from_le_bytes(buf);
        if address == 0 {
            return Ok(result);
        }
        loop {
            if result.len() >= limits::ARGS_MAX {
                return Err(Error::TOO_BIG);
            }
            let mut byte = [0];
            copy_from_user(&mut byte, address as usize)?;
            result.push(byte[0]);
            if byte[0] == 0 {
                break;
            }
            address = address.checked_add(1).ok_or(Error::FAULT)?;
        }
    }
    Err(Error::TOO_BIG)
}

pub(crate) fn exec(tf: &mut crate::arch::TrapFrame, a: [u64; 6]) -> KResult<()> {
    let p = proc::current();
    if p.threads().len() != 1 {
        return Err(Error::UNSUPPORTED);
    }
    let state = p.linux.as_ref().unwrap();
    let path = super::path(-100i64 as u64, a[0])?;
    let mut args = strings(a[1])?;
    args.pop();
    let env = strings(a[2])?;
    let executable = match path.as_str() {
        "/bin/sh" => "/linux/bin/sh",
        other => other,
    };
    let (image, pc, sp, _) = proc::spawn::prepare(
        proc::spawn::Request {
            path: executable,
            args: &args,
            handles: alloc::vec![],
            name: None,
            parent: p.pid(),
            linux: true,
            cpu: None,
        },
        Some(&env),
    )?;
    *state.image_name.lock() = executable.rsplit('/').next().unwrap_or(executable).into();
    p.vm.replace_current(&image.vm);
    *tf = crate::arch::TrapFrame::new_user(pc, sp, 0);
    crate::arch::cpu::set_user_tls(0);
    proc::current_thread()
        .unwrap()
        .linux_clear_tid
        .store(0, core::sync::atomic::Ordering::Relaxed);
    for fd in core::mem::take(&mut *state.cloexec.lock()) {
        let h = state.descriptors.lock().remove(&fd);
        state.nonblock.lock().remove(&fd);
        state.tty_duplex.lock().remove(&fd);
        for ep in state.epolls.lock().values_mut() {
            ep.remove(&fd);
        }
        if let Some(h) = h {
            let _ = p.close_handle(h);
        }
    }
    state
        .signals
        .lock()
        .retain(|_, sa| sa[..8] == 1u64.to_ne_bytes());
    state.exec_or_exit.update(0, 1);
    Ok(())
}

pub(super) fn wait(state: &proc::LinuxState, a: [u64; 6]) -> KResult<u64> {
    use crate::object::{KernelObject, signal};
    let children: alloc::vec::Vec<_> = state
        .children
        .lock()
        .iter()
        .filter(|(pid, child)| match a[0] as i32 {
            -1 => true,
            0 => child.group() == proc::current().group(),
            group if group < -1 => child.group() == group.unsigned_abs() as u64,
            wanted => **pid == wanted as u64,
        })
        .map(|(_, c)| c.clone())
        .collect();
    if children.is_empty() {
        return Ok((-10i64) as u64);
    }
    if a[2] & !(1 | 2 | 8) != 0 || a[3] != 0 {
        return Err(Error::UNSUPPORTED);
    }
    let mut mask = yarixos_abi::signals::TERMINATED;
    if a[2] & 2 != 0 { mask |= yarixos_abi::signals::STOPPED; }
    if a[2] & 8 != 0 { mask |= yarixos_abi::signals::CONTINUED; }
    while children.iter().all(|c| c.exit_code().is_none()) {
        for child in &children {
            let status = child.take_event(a[2]) as u32;
            if status != 0 {
                if a[1] != 0 {
                    copy_to_user(a[1] as usize, &status.to_le_bytes())?;
                }
                return Ok(child.pid());
            }
        }
        if a[2] & 1 != 0 {
            return Ok(0);
        }
        let pairs: alloc::vec::Vec<_> = children
            .iter()
            .map(|c| (c.signals().unwrap(), mask))
            .collect();
        if !matches!(
            signal::wait(&pairs, None, proc::current_should_stop),
            signal::WaitOutcome::Satisfied
        ) {
            return Err(Error::CANCELED);
        }
    }
    let child = children
        .iter()
        .find(|c| c.exit_code().is_some())
        .ok_or(Error::BAD_STATE)?;
    let pid = child.pid();
    let code = child.exit_code().ok_or(Error::BAD_STATE)? as i32;
    let status = match code {
        -15 | -9 | -2 | -1 => -code,
        _ => (code & 255) << 8,
    };
    let mut children = state.children.lock();
    if !children.contains_key(&pid) {
        return Ok((-10i64) as u64);
    }
    if a[1] != 0 {
        copy_to_user(a[1] as usize, &status.to_le_bytes())?;
    }
    children.remove(&pid);
    Ok(pid)
}
