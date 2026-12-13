use core::arch::asm;
use core::sync::atomic::{AtomicBool, Ordering};
pub static SLEEP: crate::once::Once<crate::acpi::Sleep> = crate::once::Once::new();
static BASE_SYSTEM: AtomicBool = AtomicBool::new(false);
static RECOVERY: AtomicBool = AtomicBool::new(false);
pub fn recovery() -> bool { RECOVERY.load(Ordering::Relaxed) }
static SAFE: AtomicBool=AtomicBool::new(false);
static DIAGNOSTICS: AtomicBool=AtomicBool::new(false);
pub fn safe()->bool{SAFE.load(Ordering::Relaxed)}
pub fn diagnostics()->bool{DIAGNOSTICS.load(Ordering::Relaxed)}
fn choose(mode:u8){
    RECOVERY.store(mode == 4, Ordering::Relaxed);
    SAFE.store(mode==2,Ordering::Relaxed);
    DIAGNOSTICS.store(mode==3,Ordering::Relaxed);
    TRY_MODE.store(matches!(mode,1..=3),Ordering::Relaxed);
}
static TRY_MODE: AtomicBool = AtomicBool::new(false);
pub fn try_mode() -> bool { TRY_MODE.load(Ordering::Relaxed) }
pub fn base_system() -> bool {
    BASE_SYSTEM.load(Ordering::Relaxed)
}

pub fn abort() -> ! {
    loop {
        // SAFETY: terminal halt on the boot processor.
        unsafe { asm!("cli", "hlt", options(nostack)) }
    }
}
#[cfg(feature = "bios")]
#[unsafe(no_mangle)]
extern "efiapi" fn efi_main() -> ! {
    // SAFETY: stage two validates this E820 region and saves it at 5400h.
    // The BIOS identity map covers low memory including the ACPI search windows.
    unsafe {
        let fb = (0x5228 as *const u32).read_unaligned() as usize;
        crate::screen::configure(fb, 1024 * 768 * 4, 1024, 768, 1024);
        choose((0x5418 as *const u8).read_volatile());
        BASE_SYSTEM.store(
            (0x417 as *const u8).read_volatile() & 3 != 0,
            Ordering::Relaxed,
        );
        let entry = 0x5400 as *const u64;
        let end = entry
            .read()
            .saturating_add(entry.add(1).read())
            .min(512 << 20) as usize;
        assert!(end >= 96 << 20);
        let ebda = (core::ptr::read_volatile(0x40e as *const u16) as usize) << 4;
        let tables = [(ebda, 1024), (0xe0000, 0x20000)]
            .into_iter()
            .flat_map(|(s, n)| (s..s + n).step_by(16))
            .find_map(|p| crate::acpi::parse(p));
        let image = 16usize << 20;
        let pe = image + ((image + 60) as *const u32).read_unaligned() as usize;
        let heap = (image + ((pe + 80) as *const u32).read_unaligned() as usize).next_multiple_of(4096);
        crate::start(image, heap, end - heap, tables)
    }
}
#[cfg(not(feature = "bios"))]
#[unsafe(no_mangle)]
extern "efiapi" fn efi_main(image: crate::efi::Handle, st: *mut crate::efi::SystemTable) -> usize {
    use crate::efi::*;
    use core::ptr::null_mut;
    // SAFETY: EFI owns these objects until ExitBootServices. LoaderData pages
    // are exclusively ours, including map scratch. No firmware calls after exit.
    unsafe {
        let bs = &*(*st).boot_services;
        let mut gop = null_mut();
        if (bs.locate_protocol)(&GOP_GUID, null_mut(), &mut gop) == SUCCESS && !gop.is_null() {
            let mode = &*(*(gop as *const Gop)).mode;
            let info = &*mode.info;
            if info.pixel_format <= 1 {
                crate::screen::rgb_order(info.pixel_format == 0);
                crate::screen::configure(
                    mode.frame_buffer_base as usize,
                    mode.frame_buffer_size,
                    info.horizontal_resolution as usize,
                    info.vertical_resolution as usize,
                    info.pixels_per_scan_line as usize,
                );
            }
        }
        recovery_choice(st, bs);
        let mut loaded = null_mut();
        if (bs.handle_protocol)(image, &LOADED_IMAGE_GUID, &mut loaded) != SUCCESS {
            return LOAD_ERROR;
        }
        let base = (*(loaded as *const LoadedImage)).image_base as usize;
        // A high-resolution compositor needs memory for the framebuffer, wallpaper
        // and windows. Smaller firmware allocations still boot the base desktop.
        let Some((arena,pages))=[65536,32768,16384].into_iter().find_map(|pages|{
            let mut arena=u32::MAX as u64;
            ((bs.allocate_pages)(ALLOCATE_MAX_ADDRESS,2,pages,&mut arena)==SUCCESS).then_some((arena,pages))
        }) else{return OUT_OF_RESOURCES};
        let mut tables = None;
        for i in 0..(*st).number_of_table_entries {
            let t = &*(*st).configuration_table.add(i);
            if t.vendor_guid
                == Guid(
                    0x8868e871,
                    0xe4f1,
                    0x11d3,
                    [0xbc, 0x22, 0, 0x80, 0xc7, 0x3c, 0x88, 0x81],
                )
                || t.vendor_guid
                    == Guid(
                        0xeb9d2d30,
                        0x2d88,
                        0x11d3,
                        [0x9a, 0x16, 0, 0x90, 0x27, 0x3f, 0xc1, 0x4d],
                    )
            {
                tables = crate::acpi::parse(t.vendor_table as usize);
                if tables.is_some() {
                    break;
                }
            }
        }
        for _ in 0..4 {
            let (mut size, mut key, mut stride, mut ver) = (pages * 4096, 0, 0, 0);
            let status =
                (bs.get_memory_map)(&mut size, arena as *mut u8, &mut key, &mut stride, &mut ver);
            if status != SUCCESS {
                return status;
            }
            let status = (bs.exit_boot_services)(image, key);
            if status == SUCCESS {
                crate::start(base, arena as usize, pages * 4096, tables)
            }
            if status != INVALID_PARAMETER {
                return status;
            }
        }
        INVALID_PARAMETER
    }
}

#[cfg(not(feature = "bios"))]
unsafe fn recovery_choice(st: *mut crate::efi::SystemTable, bs: &crate::efi::BootServices) {
    use crate::efi::{Handle, SUCCESS};
    #[repr(C)]
    struct Input {
        reset: usize,
        read: unsafe extern "efiapi" fn(*mut Input, *mut [u16; 2]) -> usize,
        wait: Handle,
    }
    // SAFETY: firmware console protocols and event services remain live until ExitBootServices.
    unsafe {
        let input = (*st).con_in as *mut Input;
        let out = (*st).con_out;
        if input.is_null() || out.is_null() {
            return;
        }
        let mut msg = [0u16; 120];
        for (dst, c) in msg
            .iter_mut()
            .zip(b"YarixOS: Enter Normal | T Try | S Safe | D Diagnostics | R Read-only data | B Base\r\nT/S/D use RAM only\r\n")
        {
            *dst = *c as u16;
        }
        ((*out).output_string)(out, msg.as_ptr());
        let mut timer = core::ptr::null_mut();
        if (bs.create_event)(0x80000000, 4, 0, core::ptr::null_mut(), &mut timer) != SUCCESS {
            return;
        }
        if (bs.set_timer)(timer, 2, 40_000_000) == SUCCESS {
            let mut events = [(*input).wait, timer];
            let mut i = 0;
            while (bs.wait_for_event)(2, events.as_mut_ptr(), &mut i) == SUCCESS && i == 0 {
                let mut key = [0; 2];
                if ((*input).read)(input, &mut key) == SUCCESS && matches!(key[1], 13 | 66 | 98 | 84 | 116 | 83 | 115 | 68 | 100 | 82 | 114) {
                    choose(match key[1] {84|116=>1,83|115=>2,68|100=>3,82|114=>4,_=>0});
                    BASE_SYSTEM.store(matches!(key[1], 66 | 98), Ordering::Relaxed);
                    break;
                }
            }
        }
        let close: unsafe extern "efiapi" fn(Handle) -> usize =
            core::mem::transmute(bs.close_event);
        close(timer);
    }
}
