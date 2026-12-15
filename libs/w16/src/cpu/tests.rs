use super::*;
#[derive(Default)]
struct Mock(u64);
impl Host for Mock {
    fn message(&mut self, _: &str, _: &str) -> Result<u16> {
        Ok(1)
    }
    fn millis(&self) -> u64 {
        self.0
    }
    fn wait_ms(&mut self, ms: u64) -> Result<()> {
        self.0 += ms;
        Ok(())
    }
    fn choose(&mut self, save: bool) -> bool {
        save
    }
}
fn cpu() -> Cpu {
    let image = Image::load(include_bytes!("../../../../assets/examples/w16/edit.exe")).unwrap();
    let mut reg = [0; 8];
    reg[4] = image.sp;
    Cpu {
        upper: [0; 8],
        reg,
        image,
        messages: Default::default(),
        drive: Default::default(),
        menu: Default::default(),
        graphics: Default::default(),
        heap: Default::default(),
        user: Default::default(),
        remaining: 10000,
        last: (0, 0),
        flags: 0,
        es: 0,
        depth: 0,
    }
}
fn call(c: &mut Cpu, api: Api, words: &[u16], host: &mut impl Host) -> u16 {
    let sp = c.reg[4];
    for &v in words {
        c.push(v).unwrap()
    }
    let id = API
        .iter()
        .position(|a| core::mem::discriminant(&a.3) == core::mem::discriminant(&api))
        .unwrap();
    c.api(id as u16, host).unwrap();
    assert_eq!(c.reg[4], sp);
    c.reg[0]
}
#[test]
fn edits_and_undo() {
    let mut c = cpu();
    c.user.text = Some("draft".into());
    let ds = c.image.ds;
    let mut h = Mock::default();
    call(&mut c, Api::SendMessage, &[2, 0x401, 0, 5, 0], &mut h);
    call(&mut c, Api::SendMessage, &[2, 0x412, 0, ds, 32], &mut h);
    assert_eq!(c.user.text.as_deref(), Some("PadX"));
    assert_eq!(
        call(&mut c, Api::SendMessage, &[2, 0x417, 0, 0, 0], &mut h),
        1
    );
    assert_eq!(c.user.text.as_deref(), Some("draft"));
}
#[test]
fn timer_peek_and_kill() {
    let mut c = cpu();
    let mut h = Mock::default();
    let ds = c.image.ds;
    assert_eq!(call(&mut c, Api::SetTimer, &[1, 7, 25, 0, 0], &mut h), 7);
    assert_eq!(
        call(&mut c, Api::PeekMessage, &[ds, 128, 0, 0, 0, 1], &mut h),
        0
    );
    assert_eq!(
        call(&mut c, Api::GetMessage, &[ds, 128, 0, 0, 0], &mut h),
        1
    );
    assert_eq!(h.0, 25);
    assert_eq!(c.read_at((ds, 128), 2), Ok(0x113));
    assert_eq!(call(&mut c, Api::KillTimer, &[1, 7], &mut h), 1);
}
#[test]
fn menu_and_dialog_buffer() {
    let mut c = cpu();
    let ds = c.image.ds;
    let mut h = Mock::default();
    c.image.strings.push((
        0x8004,
        5,
        b"\0\0\0\0\x90\0File\0\x80\0\x29\0&Open\0".to_vec(),
    ));
    let menu = call(&mut c, Api::LoadMenu, &[ds, 0, 5], &mut h);
    let sub = call(&mut c, Api::GetSubMenu, &[menu, 0], &mut h);
    assert_eq!(call(&mut c, Api::GetMenuItemID, &[sub, 0], &mut h), 41);
    assert_eq!(c.menu.commands[0].1, "Open");
    let ofn = c.buffer((ds, 128), 64).unwrap();
    ofn[0] = 64;
    ofn[24] = 200;
    ofn[26..28].copy_from_slice(&ds.to_le_bytes());
    ofn[28] = 16;
    assert_eq!(call(&mut c, Api::GetOpenFileName, &[ds, 128], &mut h), 0);
    assert_eq!(call(&mut c, Api::GetSaveFileName, &[ds, 128], &mut h), 1);
    assert_eq!(c.string((ds, 200)), Ok("NOTE.TXT"));
}
#[test]
fn virtual_drive_is_private_and_case_insensitive() {
    let mut h = Mock::default();
    let mut d = drive::Drive::default();
    assert!(!d.open("../outside", true, &mut h));
    assert!(!d.open("NOTE.TXT", true, &mut h));
    assert!(d.open("C:\\SAMPLE.TXT", true, &mut h));
    assert_eq!(d.write(b"hello", &mut h), Some(5));
    assert!(d.close(&mut h));
    assert!(d.open("sample.txt", false, &mut h));
    assert_eq!(d.seek(-2, 2, &mut h), Some(3));
    assert_eq!(d.read(20, &mut h).unwrap(), b"lo");
    assert!(!drive::Drive::default().open("sample.txt", false, &mut h));
}
#[test]
fn startup_and_dynamic_export() {
    let mut c = cpu();
    let ds = c.image.ds;
    let mut h = Mock::default();
    call(&mut c, Api::InitTask, &[], &mut h);
    assert_eq!(c.string((c.es, c.reg[3])), Ok(""));
    c.buffer((ds, 128), 11)
        .unwrap()
        .copy_from_slice(b"KERNEL.DLL\0");
    let module = call(&mut c, Api::LoadLibrary, &[ds, 128], &mut h);
    let off = call(&mut c, Api::GetProcAddress, &[module, 0, 3], &mut h);
    assert_eq!(c.reg[2], GATE);
    c.far(GATE, off, &mut h).unwrap();
    assert_eq!(c.reg[0], 0x0b03);
}

#[test]
fn dialog_callback_and_controls() {
    struct Form;
    impl Host for Form {
        fn message(&mut self, _: &str, _: &str) -> Result<u16> {
            panic!()
        }
        fn modal(&mut self, d: &mut Template) -> Result<u16> {
            assert_eq!(d.title, "W16Run sample");
            assert_eq!(d.controls[1].text, "42");
            assert_eq!(d.controls[2].kind, ControlKind::Check);
            d.controls[1].text = "57".into();
            Ok(1)
        }
    }
    let bytes = include_bytes!("../../../../assets/examples/w16/phase4.exe");
    let image = Image::load(bytes).unwrap();
    let resource = &image.strings[0].2;
    for n in 0..resource.len() {
        assert!(Template::parse(&resource[..n], 0).is_err());
    }
    assert_eq!(image.run_diagnostic(&mut Form), Ok(57));
}

#[test]
fn compiler_arithmetic() {
    fn run(code: &[u8]) -> Result<u16> {
        let mut c = cpu();
        c.image.segments[0].bytes = code.to_vec();
        c.image.ip = 0;
        c.push(0)?;
        c.push(0)?;
        c.execute(&mut Mock::default())
    }
    assert_eq!(
        run(&[0xb8, 0xf9, 0xff, 0x99, 0xbb, 3, 0, 0xf7, 0xfb, 0xcb]),
        Ok(0xfffe)
    );
    assert_eq!(
        run(&[0xb8, 0, 1, 0xb3, 1, 0xf6, 0xf3, 0xcb]),
        Err(Error::Divide)
    );
    assert_eq!(run(&[0x31, 0xc0, 0xf7, 0xf0, 0xcb]), Err(Error::Divide));
    assert_eq!(
        run(&[0xb8, 0, 0, 0xba, 0, 0x80, 0xbb, 255, 255, 0xf7, 0xfb, 0xcb]),
        Err(Error::Divide)
    );
    assert_eq!(
        run(&[0xb8, 1, 0, 0xc1, 0xe0, 4, 0xf7, 0xd8, 0xd1, 0xf8, 0xcb]),
        Ok(0xfff8)
    );
    assert_eq!(
        run(&[0xb8, 0x80, 0, 0x0f, 0xbe, 0xc0, 0xff, 0xc0, 0xcb]),
        Ok(0xff81)
    );
    assert_eq!(
        run(&[0xb8, 0x80, 0, 0xd0, 0xc0, 0x0f, 0x92, 0xc4, 0xcb]),
        Ok(0x101)
    );
}

#[test]
fn more_imports() {
    let mut c = cpu();
    let mut host = Mock(0x12345);
    assert_eq!(call(&mut c, Api::GetTickCount, &[], &mut host), 0x2345);
    assert_eq!(c.reg[2], 1);
    assert_eq!(call(&mut c, Api::MulDiv, &[65533, 3, 2], &mut host), 65531);
    assert_eq!(call(&mut c, Api::GetDeviceCaps, &[1, 88], &mut host), 96);
    assert_eq!(
        call(&mut c, Api::SetBkColor, &[1, 0xab, 0xcdef], &mut host),
        65535
    );
    assert_eq!(call(&mut c, Api::GetBkColor, &[1], &mut host), 0xcdef);
    assert_eq!(c.reg[2], 0xab);
    let h = call(&mut c, Api::GlobalAlloc, &[2, 0, 64], &mut host);
    call(&mut c, Api::GlobalLock, &[h], &mut host);
    assert_eq!(call(&mut c, Api::GlobalFlags, &[h], &mut host), 1);
    assert_eq!(call(&mut c, Api::GlobalHandle, &[h], &mut host), h);
}

#[test]
fn timer_proc_and_paint_coalescing() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    let cs = c.image.cs;
    // mov word ptr [120], 42; retf 10
    c.image.segments[0].bytes = vec![0xc7, 6, 120, 0, 42, 0, 0xca, 10, 0];
    c.user.frame = true;
    c.user.visible = true;
    assert_eq!(
        call(&mut c, Api::SetTimer, &[1, 7, 25, cs, 0], &mut host),
        7
    );
    let args = [ds, 128, 0, 0, 0];
    assert_eq!(call(&mut c, Api::GetMessage, &args, &mut host), 1);
    assert_eq!(host.0, 25);
    call(&mut c, Api::DispatchMessage, &args[..2], &mut host);
    assert_eq!(c.read_at((ds, 120), 0), Ok(42));
    for _ in 0..2 {
        assert_eq!(
            call(&mut c, Api::InvalidateRect, &[1, 0, 0, 1], &mut host),
            1
        );
    }
    assert!(c.take_paint());
    assert!(!c.take_paint());
}

#[test]
fn directories_openfile_and_isolation() {
    let mut c = cpu();
    let ds = c.image.ds;
    let mut h = Mock::default();
    for (off, s) in [
        (128, "work"),
        (144, "notes.txt"),
        (160, "C:\\"),
        (180, "../x"),
        (204, "D:\\file"),
    ] {
        let dst = c.buffer((ds, off), s.len() + 1).unwrap();
        dst[..s.len()].copy_from_slice(s.as_bytes());
        dst[s.len()] = 0;
    }
    assert_eq!(
        call(&mut c, Api::CreateDirectory, &[ds, 128, 0, 0], &mut h),
        1
    );
    assert_eq!(
        call(&mut c, Api::SetCurrentDirectory, &[ds, 128], &mut h),
        1
    );
    assert_eq!(
        call(&mut c, Api::GetCurrentDirectory, &[0, 64, ds, 220], &mut h),
        7
    );
    assert_eq!(c.string((ds, 220)), Ok("C:\\WORK"));
    assert_eq!(
        call(&mut c, Api::OpenLegacy, &[ds, 144, ds, 260, 0x1000], &mut h),
        5
    );
    assert_eq!(c.string((ds, 268)), Ok("C:\\WORK\\NOTES.TXT"));
    assert_eq!(c.drive.write(b"hello", &mut h), Some(5));
    assert!(c.drive.close(&mut h));
    assert_eq!(
        call(&mut c, Api::SetCurrentDirectory, &[ds, 160], &mut h),
        1
    );
    assert_eq!(call(&mut c, Api::RemoveDirectory, &[ds, 128], &mut h), 0);
    assert!(c.drive.open("work/NOTES.txt", false, &mut h));
    assert_eq!(c.drive.read(8, &mut h).unwrap(), b"hello");
    assert!(c.drive.close(&mut h));
    for name in [
        "../x",
        "C:\\..\\x",
        "D:\\file",
        r"\\server\share",
        "missing/file",
        "C:/TEMP/../../x",
    ] {
        assert!(!c.drive.open(name, true, &mut h));
    }
    assert_eq!(
        call(&mut c, Api::OpenLegacy, &[0, 0, ds, 260, 0x8200], &mut h),
        5
    );
    assert_eq!(call(&mut c, Api::RemoveDirectory, &[ds, 128], &mut h), 1);
}

#[test]
fn private_ini_roundtrip_and_delete() {
    let mut c = cpu();
    let ds = c.image.ds;
    let mut h = Mock::default();
    for (off, b) in [
        (128, &b"Main\0"[..]),
        (144, b"Size\0"),
        (160, b"123\0"),
        (176, b"config.ini\0"),
        (192, b"size\0"),
    ] {
        c.buffer((ds, off), b.len()).unwrap().copy_from_slice(b);
    }
    let get = [ds, 128, ds, 192, 7, ds, 176];
    assert_eq!(call(&mut c, Api::GetPrivateProfileInt, &get, &mut h), 7);
    assert_eq!(
        call(
            &mut c,
            Api::WritePrivateProfileString,
            &[ds, 128, ds, 144, ds, 160, ds, 176],
            &mut h
        ),
        1
    );
    assert_eq!(call(&mut c, Api::GetPrivateProfileInt, &get, &mut h), 123);
    assert_eq!(
        call(
            &mut c,
            Api::GetPrivateProfileString,
            &[ds, 128, ds, 192, 0, 0, ds, 210, 3, ds, 176],
            &mut h
        ),
        2
    );
    assert_eq!(c.string((ds, 210)), Ok("12"));
    assert_eq!(call(&mut c, Api::GetProfileInt, &get[..5], &mut h), 7);
    assert_eq!(
        call(
            &mut c,
            Api::WritePrivateProfileString,
            &[ds, 128, ds, 144, 0, 0, ds, 176],
            &mut h
        ),
        1
    );
    assert_eq!(call(&mut c, Api::GetPrivateProfileInt, &get, &mut h), 7);
}

#[test]
fn heap_growth_keeps_stack_and_data() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    let h = call(&mut c, Api::LocalAlloc, &[2, 4], &mut host);
    assert_ne!(h, 0);
    let ptr = c.local_addr(h).unwrap();
    c.buffer((ds, ptr), 4).unwrap().copy_from_slice(b"abc\0");
    assert_eq!(
        call(&mut c, Api::LocalReAlloc, &[h, 4096, 66], &mut host),
        h
    );
    assert_eq!(c.string((ds, c.local_addr(h).unwrap())), Ok("abc"));
    assert_eq!(
        call(&mut c, Api::LocalReAlloc, &[h, 65535, 66], &mut host),
        0
    );
    assert_eq!(c.string((ds, c.local_addr(h).unwrap())), Ok("abc"));
}

#[test]
fn classic_colors_clock_and_cdecl_formatting() {
    let mut c = cpu();
    let mut h = Mock::default();
    assert_eq!(call(&mut c, Api::GetSysColor, &[13], &mut h), 0);
    assert_eq!(c.reg[2], 0x80);
    c.reg[0] = 0x2a00;
    c.dos(&mut h).unwrap();
    assert_eq!((c.reg[1], c.reg[2]), (1980, 0x101));
    c.reg[0] = 0x2c00;
    c.dos(&mut h).unwrap();
    assert_eq!((c.reg[1], c.reg[2]), (0, 0));
    let ds = c.image.ds;
    let fmt = b"%d%c%02d %%\0";
    c.buffer((ds, 100), fmt.len()).unwrap().copy_from_slice(fmt);
    for x in [5, 58, 12, ds, 100, ds, 160] {
        c.push(x).unwrap();
    }
    let sp = c.reg[4];
    assert_eq!(c.wsprintf().unwrap(), 7);
    assert_eq!(c.reg[4], sp);
    assert_eq!(c.string((ds, 160)).unwrap(), "12:05 %");
}

#[test]
fn immediate_and_indirect_far_jumps_preserve_return_frame() {
    for indirect in [false, true] {
        let mut c = cpu();
        let cs = c.image.cs.to_le_bytes();
        let ds = c.image.ds;
        c.buffer((ds, 120), 4)
            .unwrap()
            .copy_from_slice(&[5, 0, cs[0], cs[1]]);
        let mut code = if indirect {
            vec![0xff, 0x2e, 120, 0, 0x90]
        } else {
            vec![0xea, 5, 0, cs[0], cs[1]]
        };
        code.extend_from_slice(&[0xb8, 42, 0, 0xcb]);
        c.image.segments[0].bytes = code;
        c.image.ip = 0;
        let sp = c.reg[4];
        c.push(0).unwrap();
        c.push(0).unwrap();
        assert_eq!(c.execute(&mut Mock::default()), Ok(42));
        assert_eq!(c.reg[4], sp);
    }
}

#[test]
fn indexed_bitmap_scan_and_repaint() {
    let mut c = cpu();
    let ds = c.image.ds;
    let mut host = Mock::default();
    let info = c.buffer((ds, 128), 48).unwrap();
    info.fill(0);
    info[0] = 40;
    info[4] = 2;
    info[8] = 4;
    info[12] = 1;
    info[14] = 1;
    info[46] = 255;
    c.buffer((ds, 200), 8)
        .unwrap()
        .copy_from_slice(&[0x80, 0, 0, 0, 0x40, 0, 0, 0]);
    assert_eq!(
        call(
            &mut c,
            Api::SetDIBitsToDevice,
            &[1, 0, 0, 2, 2, 0, 0, 0, 2, ds, 200, ds, 128, 0],
            &mut host
        ),
        2
    );
    assert_eq!(
        c.graphics.ops,
        vec![Draw::Bitmap(0, 0, 2, vec![0, 0xff0000, 0xff0000, 0])]
    );
    c.invalidate();
    call(&mut c, Api::BeginPaint, &[1, ds, 128], &mut host);
    assert!(!c.take_paint());
    assert!(c.graphics.ops.is_empty());
}

#[test]
fn shell_startup_apis_balance_stack_and_keep_handles_local() {
    let mut c = cpu();
    let mut h = Mock::default();
    let ds = c.image.ds;
    let p = (ds, 32);
    c.buffer(p, 8).unwrap().copy_from_slice(b"DISPLAY\0");
    let dc = call(&mut c, Api::CreateIC, &[ds, 32, 0, 0, 0, 0, 0, 0], &mut h);
    assert!(dc >= 2);
    assert_eq!(call(&mut c, Api::DeleteDC, &[dc], &mut h), 1);
    let f = call(&mut c, Api::RegisterClipboardFormat, &[ds, 32], &mut h);
    assert_eq!(f, 0xc000);
    assert_eq!(
        call(&mut c, Api::RegisterClipboardFormat, &[ds, 32], &mut h),
        f
    );
    let bitmap = call(&mut c, Api::CreateBitmap, &[8, 8, 1, 1, 0, 0], &mut h);
    assert_eq!(bitmap, 600);
    assert_eq!(call(&mut c, Api::DeleteObject, &[bitmap], &mut h), 1);
    let mut font = [0; 15];
    font[0] = 18;
    let id = call(&mut c, Api::CreateFont, &font, &mut h);
    assert_eq!(id, 256);
    call(&mut c, Api::SelectObject, &[1, id], &mut h);
    assert_eq!(call(&mut c, Api::GetTextMetrics, &[1, ds, 32], &mut h), 1);
    assert_eq!(c.read_at(p, 0).unwrap(), 18);
    assert_eq!(call(&mut c, Api::DdeInitialize, &[0; 8], &mut h), 0x4006);
    let cs = c.image.cs;
    c.buffer((ds, 64), 4).unwrap().fill(0);
    assert_eq!(
        call(
            &mut c,
            Api::DdeInitialize,
            &[ds, 64, cs, 0, 0, 0, 0, 0],
            &mut h
        ),
        0
    );
    assert_eq!(c.read_at((ds, 64), 0).unwrap(), 1);
    assert_eq!(
        call(&mut c, Api::DdeFreeStringHandle, &[0, 1, 0, 42], &mut h),
        0
    );
    assert_eq!(call(&mut c, Api::DdeGetLastError, &[0, 1], &mut h), 0x4006);
    assert_eq!(call(&mut c, Api::DdeGetLastError, &[0, 1], &mut h), 0);
    assert_eq!(call(&mut c, Api::DdeUninitialize, &[0, 1], &mut h), 1);
    assert_eq!(call(&mut c, Api::SetHandleCount, &[64], &mut h), 64);
}

#[test]
fn menu_updates_preserve_popup_ranges_and_ids() {
    let mut c = cpu();
    let ds = c.image.ds;
    let mut h = Mock::default();
    c.image.strings.push((
        0x8004,
        5,
        b"\0\0\0\0\x10\0File\0\x80\0\x29\0&Open\0\x90\0Help\0\x80\0\x2a\0About\0".to_vec(),
    ));
    let root = call(&mut c, Api::LoadMenu, &[ds, 0, 5], &mut h);
    let sub = call(&mut c, Api::GetSubMenu, &[root, 0], &mut h);
    c.buffer((ds, 100), 6).unwrap().copy_from_slice(b"&Save\0");
    assert_eq!(
        call(
            &mut c,
            Api::InsertMenu,
            &[sub, 0, 0x400, 50, ds, 100],
            &mut h
        ),
        1
    );
    assert_eq!(c.menu.commands[0].1, "Save");
    assert_eq!(c.menu.groups[1], ("Help".into(), 2, 3));
    assert_eq!(
        call(&mut c, Api::ModifyMenu, &[root, 50, 8, 51, ds, 100], &mut h),
        1
    );
    assert_eq!(call(&mut c, Api::GetMenuState, &[root, 51, 0], &mut h), 8);
    assert_eq!(call(&mut c, Api::DeleteMenu, &[sub, 0, 0x400], &mut h), 1);
    assert_eq!(c.menu.groups[1], ("Help".into(), 1, 2));
    assert_eq!(
        call(&mut c, Api::AppendMenu, &[sub, 16, root, ds, 100], &mut h),
        0
    );
    assert_eq!(call(&mut c, Api::RemoveMenu, &[root, 0, 0x400], &mut h), 1);
    assert_eq!(call(&mut c, Api::GetMenuItemID, &[sub, 0], &mut h), 41);
    assert_eq!(c.menu.commands.len(), 1);
}
#[test]
fn temp_names_are_reserved_and_unlinked_only_in_the_virtual_drive() {
    let mut c = cpu();
    let ds = c.image.ds;
    let mut h = Mock::default();
    c.buffer((ds, 50), 4).unwrap().copy_from_slice(b"TMP\0");
    for id in 1..=2 {
        assert_eq!(
            call(
                &mut c,
                Api::GetTempFileName,
                &[0, ds, 50, 0, ds, 128],
                &mut h
            ),
            id
        );
    }
    assert_eq!(c.string((ds, 128)), Ok(r"C:\TEMP\TMP0002.TMP"));
    for fail in [false, true] {
        c.reg[0] = 0x4100;
        c.reg[2] = 128;
        c.dos(&mut h).unwrap();
        assert_eq!(c.flags & 1 != 0, fail);
    }
    assert_eq!(
        call(
            &mut c,
            Api::GetTempFileName,
            &[0, ds, 50, 42, ds, 128],
            &mut h
        ),
        42
    );
    assert_eq!(c.drive.files.len(), 1);
}
#[test]
fn far_format_args_and_device_queries_balance_stack() {
    let mut c = cpu();
    let ds = c.image.ds;
    let mut h = Mock::default();
    c.buffer((ds, 50), 4).unwrap().copy_from_slice(b"%ls\0");
    c.buffer((ds, 70), 5).unwrap().copy_from_slice(b"Test\0");
    c.buffer((ds, 80), 2)
        .unwrap()
        .copy_from_slice(&70u16.to_le_bytes());
    c.buffer((ds, 82), 2)
        .unwrap()
        .copy_from_slice(&ds.to_le_bytes());
    assert_eq!(
        call(&mut c, Api::WvsPrintf, &[ds, 128, ds, 50, ds, 80], &mut h),
        4
    );
    assert_eq!(c.string((ds, 128)), Ok("Test"));
    for api in [
        Api::MidiInGetNumDevs,
        Api::MidiOutGetNumDevs,
        Api::AuxGetNumDevs,
    ] {
        assert_eq!(call(&mut c, api, &[], &mut h), 0);
    }
    let mut args = [0; 11];
    args[2] = 65535;
    assert_eq!(call(&mut c, Api::WaveInOpen, &args, &mut h), 6);
    assert_eq!(call(&mut c, Api::WaveOutOpen, &[0; 11], &mut h), 2);
}

#[test]
fn nested_controls_clip_paint_and_route_clicks() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    let pane = c
        .add_child(Child::new(
            "".into(),
            (0, 0),
            7,
            1,
            "pane",
            (0x1000, 0),
            [10, 20, 100, 50],
        ))
        .unwrap();
    let button = c
        .add_child(Child::new(
            "Open".into(),
            (0, 0),
            8,
            pane,
            "button",
            (0x1000, 0),
            [80, 30, 70, 40],
        ))
        .unwrap();
    let frame = Draw::Line(2, 3, 4, 5, 0);
    c.graphics.ops.push(frame.clone());
    assert_eq!(
        call(&mut c, Api::BeginPaint, &[pane, ds, 128], &mut host),
        pane
    );
    call(&mut c, Api::Rectangle, &[pane, 1, 2, 10, 12], &mut host);
    call(&mut c, Api::EndPaint, &[pane, ds, 128], &mut host);
    assert_eq!(c.graphics.ops, [frame]);
    let mut out = Vec::new();
    c.compose_children(&mut out);
    assert!(
        out.iter()
            .any(|op| matches!(op, Draw::Rect(11, 22, 20, 32, ..)))
    );
    assert!(out.contains(&Draw::Clip(Some([90, 50, 110, 70]))));
    assert_eq!(c.child_event(0x202, 0, 95, 54), [pane, 0x111, 8, button, 0]);
    assert_eq!(c.child_event(0x202, 0, 120, 54)[0], 1);
    c.user.children[0].visible = false;
    assert_eq!(c.child_event(0x202, 0, 95, 54)[0], 1);
}

#[test]
fn clip_cursor_and_temp_storage_stay_private() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    c.buffer((ds, 128), 8)
        .unwrap()
        .copy_from_slice(&[10, 0, 20, 0, 30, 0, 40, 0]);
    assert_eq!(call(&mut c, Api::ClipCursor, &[ds, 128], &mut host), 1);
    assert_eq!(c.child_event(0x200, 1, 0, 50), [1, 0x200, 1, 10, 39]);
    assert_eq!(call(&mut c, Api::ClipCursor, &[0, 0], &mut host), 1);
    assert_eq!(c.child_event(0x200, 1, 0, 50), [1, 0x200, 1, 0, 50]);
    assert!(c.drive.open("C:/TEMP/image.tmp", true, &mut host));
    assert_eq!(c.drive.seek(1_000_000, 0, &mut host), Some(1_000_000));
    assert_eq!(c.drive.write(&[42], &mut host), Some(1));
    assert_eq!(c.drive.seek(2_097_153, 0, &mut host), None);
    assert!(c.drive.close(&mut host));
    assert!(c.drive.open("image.tmp", true, &mut host));
    assert_eq!(c.drive.seek(1_000_000, 0, &mut host), None);
}

#[test]
fn mci_plays_session_wave_and_releases_device() {
    #[derive(Default)]
    struct Output(usize);
    impl Host for Output {
        fn audio_available(&self) -> bool {
            true
        }
        fn audio_submit(&mut self, s: Vec<i16>, _: bool) -> bool {
            self.0 = s.len();
            true
        }
        fn message(&mut self, _: &str, _: &str) -> Result<u16> {
            Ok(1)
        }
    }
    let mut host = Output::default();
    let mut c = cpu();
    let ds = c.image.ds;
    let mut wave=b"RIFF\x74\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x50\0\0\0".to_vec();
    wave.extend([150; 80]);
    c.drive.files.insert("TEST.WAV".into(), wave);
    c.buffer((ds, 160), 9)
        .unwrap()
        .copy_from_slice(b"TEST.WAV\0");
    c.buffer((ds, 140), 4)
        .unwrap()
        .copy_from_slice(&[160, 0, ds as u8, (ds >> 8) as u8]);
    let mut cmd = |id, op, flags| {
        let sp = c.reg[4];
        for arg in [id, op, 0, flags, ds, 128] {
            c.push(arg).unwrap()
        }
        let result = c.audio_call(Api::MciSendCommand, &mut host).unwrap();
        assert_eq!(sp, c.reg[4]);
        result
    };
    assert_eq!(cmd(0, 0x803, 0x200), 0);
    assert_eq!(cmd(1, 0x806, 2), 0);
    assert_eq!(cmd(1, 0x804, 0), 0);
    assert_eq!(cmd(1, 0x806, 2), 257);
    assert_eq!(host.0, 960);
}

#[test]
fn paired_button_inversions_preserve_labels() {
    let mut c = cpu();
    let mut host = Mock::default();
    let label = Draw::Text(5, 5, "+".into(), 12, 0);
    c.graphics.ops.push(label.clone());
    call(&mut c, Api::SetROP2, &[1, 6], &mut host);
    let rect = [1, 0, 0, 30, 20, 3, 3];
    call(&mut c, Api::RoundRect, &rect, &mut host);
    assert_eq!(c.graphics.ops.last(), Some(&Draw::Invert(0, 0, 30, 20)));
    call(&mut c, Api::RoundRect, &rect, &mut host);
    call(&mut c, Api::SetROP2, &[1, 10], &mut host);
    call(&mut c, Api::RoundRect, &rect, &mut host);
    assert!(matches!(c.graphics.ops.last(), Some(Draw::XorRect(..))));
    call(&mut c, Api::RoundRect, &rect, &mut host);
    assert_eq!(c.graphics.ops, [label]);
}

#[test]
fn movable_handle_survives_relocation_and_free() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    let h = call(&mut c, Api::LocalAlloc, &[0x42, 8], &mut host);
    let first = c.read_at((ds, h), 0).unwrap();
    assert_ne!(first, h);
    assert_eq!(first, call(&mut c, Api::LocalLock, &[h], &mut host));
    c.buffer((ds, first), 4).unwrap().copy_from_slice(b"abc\0");
    let fixed = call(&mut c, Api::LocalAlloc, &[0, 32], &mut host);
    assert_ne!(fixed, 0);
    assert_eq!(
        call(&mut c, Api::LocalReAlloc, &[h, 128, 0x42], &mut host),
        0
    );
    call(&mut c, Api::LocalUnlock, &[h], &mut host);
    assert_eq!(
        call(&mut c, Api::LocalReAlloc, &[h, 128, 0x42], &mut host),
        h
    );
    let second = c.read_at((ds, h), 0).unwrap();
    assert_ne!(first, second);
    assert_eq!(c.string((ds, second)), Ok("abc"));
    assert_eq!(call(&mut c, Api::LocalFree, &[h], &mut host), 0);
    assert_eq!(call(&mut c, Api::LocalAlloc, &[0, 4], &mut host), h);
}

#[test]
fn cursor_and_update_region() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    call(&mut c, Api::SetCursorPos, &[42, 72], &mut host);
    call(&mut c, Api::GetCursorPos, &[ds, 80], &mut host);
    assert_eq!(c.read_at((ds, 80), 0), Ok(42));
    assert_eq!(c.read_at((ds, 80), 2), Ok(72));
    c.invalidate();
    assert_eq!(
        call(&mut c, Api::GetUpdateRect, &[1, ds, 80, 0], &mut host),
        1
    );
    call(&mut c, Api::ValidateRect, &[1, 0, 0], &mut host);
    assert_eq!(
        call(&mut c, Api::GetUpdateRect, &[1, ds, 80, 0], &mut host),
        0
    );
}

#[test]
fn clipboard_ownership_locks_and_encoding() {
    use Api::*;
    let mut c = cpu();
    let mut h = Mock::default();
    c.import_text("café €\nline\0ignored").unwrap();
    assert_eq!(call(&mut c, GetClipboardData, &[1], &mut h), 0);
    assert_eq!(call(&mut c, OpenClipboard, &[1], &mut h), 1);
    assert_eq!(call(&mut c, OpenClipboard, &[2], &mut h), 0);
    let data = call(&mut c, GetClipboardData, &[1], &mut h);
    assert_eq!(c.buffer((data, 0), 13).unwrap(), b"caf\xe9 \x80\r\nline\0");
    assert_eq!(call(&mut c, EnumClipboardFormats, &[0], &mut h), 1);
    assert_eq!(call(&mut c, GlobalFree, &[data], &mut h), data);
    assert_eq!(call(&mut c, EmptyClipboard, &[], &mut h), 1);
    assert_eq!(call(&mut c, GlobalFlags, &[data], &mut h), 0x8000);
    assert_eq!(call(&mut c, GetClipboardOwner, &[], &mut h), 1);
    assert_eq!(call(&mut c, SetClipboardData, &[1, 0xabcd], &mut h), 0);
    let text = call(&mut c, GlobalAlloc, &[2, 0, 3], &mut h);
    c.buffer((text, 0), 3).unwrap().copy_from_slice(b"abc");
    assert_eq!(call(&mut c, SetClipboardData, &[1, text], &mut h), 0);
    c.buffer((text, 0), 3).unwrap()[2] = 0;
    call(&mut c, GlobalLock, &[text], &mut h);
    assert_eq!(call(&mut c, SetClipboardData, &[1, text], &mut h), 0);
    call(&mut c, GlobalUnlock, &[text], &mut h);
    assert_eq!(call(&mut c, SetClipboardData, &[1, text], &mut h), text);
    let bitmap = call(&mut c, CreateCompatibleBitmap, &[1, 4, 4], &mut h);
    assert_eq!(call(&mut c, SetClipboardData, &[2, bitmap], &mut h), bitmap);
    assert_eq!(call(&mut c, EnumClipboardFormats, &[1], &mut h), 2);
    assert_eq!(call(&mut c, DeleteObject, &[bitmap], &mut h), 0);
    assert_eq!(call(&mut c, CloseClipboard, &[], &mut h), 1);
    assert_eq!(call(&mut c, CloseClipboard, &[], &mut h), 0);
}
#[test]
fn dib_bottom_up_scan_transfer_and_clipped_stretch() {
    use Api::*;
    let mut c = cpu();
    let mut h = Mock::default();
    let ds = c.image.ds;
    let bitmap = call(&mut c, CreateCompatibleBitmap, &[1, 1, 2], &mut h);
    let hdr = c.buffer((ds, 128), 40).unwrap();
    hdr.fill(0);
    hdr[0] = 40;
    assert_eq!(
        call(
            &mut c,
            GetDIBits,
            &[1, bitmap, 0, 2, 0, 0, ds, 128, 0],
            &mut h
        ),
        2
    );
    assert_eq!(c.read_at((ds, 128), 14), Ok(24));
    c.buffer((ds, 200), 8)
        .unwrap()
        .copy_from_slice(&[255, 0, 0, 77, 0, 0, 255, 88]);
    assert_eq!(
        call(
            &mut c,
            SetDIBits,
            &[1, bitmap, 0, 2, ds, 200, ds, 128, 0],
            &mut h
        ),
        2
    );
    assert_eq!(
        call(
            &mut c,
            GetDIBits,
            &[1, bitmap, 1, 1, ds, 220, ds, 128, 0],
            &mut h
        ),
        1
    );
    assert_eq!(c.buffer((ds, 220), 4).unwrap(), &[0, 0, 255, 0]);
    let dc = call(&mut c, CreateCompatibleDC, &[1], &mut h);
    call(&mut c, SelectObject, &[dc, bitmap], &mut h);
    assert_eq!(
        call(
            &mut c,
            StretchDIBits,
            &[
                dc, 65535, 0, 2, 2, 0, 0, 1, 2, ds, 200, ds, 128, 0, 0xcc, 0x20
            ],
            &mut h
        ),
        2
    );
    assert_eq!(
        c.graphics.bitmaps[(bitmap - 600) as usize]
            .as_ref()
            .unwrap()
            .1,
        [0xff0000, 255]
    );
}
#[test]
fn caret_blink_is_overlay_only() {
    use Api::*;
    let mut c = cpu();
    let mut h = Mock::default();
    call(&mut c, CreateCaret, &[1, 0, 2, 12], &mut h);
    call(&mut c, SetCaretPos, &[5, 8], &mut h);
    call(&mut c, ShowCaret, &[1], &mut h);
    let mut overlay = vec![];
    assert_eq!(c.caret_overlay(&mut overlay, 10), Some(530));
    assert_eq!(overlay, vec![Draw::Invert(5, 8, 7, 20)]);
    overlay.clear();
    assert_eq!(c.caret_overlay(&mut overlay, 530), Some(1060));
    assert!(overlay.is_empty() && c.graphics.ops.is_empty());
    call(&mut c, HideCaret, &[1], &mut h);
    assert_eq!(c.caret_overlay(&mut overlay, 1100), None);
    assert_eq!(call(&mut c, DestroyCaret, &[], &mut h), 1);
}

#[test]
fn mdi_dispatch_focus_layout_and_close() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    c.user.frame = true;
    c.user.visible = true;
    c.user.mdi = true;
    c.image.segments[0].bytes = vec![0xc7, 6, 120, 0, 42, 0, 0x31, 0xc0, 0xca, 10, 0];
    c.user.classes.push(("VIEW".into(), (c.image.cs, 0), 0, 0));
    c.buffer((ds, 160), 10)
        .unwrap()
        .copy_from_slice(b"VIEW\0TEST\0");
    for (i, w) in [160, ds, 165, ds, 0, 0x8000, 0, 0, 0, 0, 0, 0, 0]
        .iter()
        .enumerate()
    {
        c.buffer((ds, 200 + i as u16 * 2), 2)
            .unwrap()
            .copy_from_slice(&w.to_le_bytes());
    }
    let mut send = |c: &mut Cpu, m, w, seg, off| {
        call(c, Api::SendMessage, &[0x300, m, w, seg, off], &mut host)
    };
    let a = send(&mut c, 0x220, 0, ds, 200);
    assert_eq!(c.read_at((ds, 120), 0), Ok(42));
    let b = send(&mut c, 0x220, 0, ds, 200);
    assert_ne!(a, b);
    assert_eq!(send(&mut c, 0x229, 0, 0, 0), b);
    send(&mut c, 0x224, b, 0, 0);
    assert_eq!(send(&mut c, 0x229, 0, 0, 0), a);
    assert_eq!(c.child_event(0x201, 0, 45, 45)[0], a);
    send(&mut c, 0x226, 0, 0, 0);
    assert_eq!(c.child_size(a), (320, 480));
    send(&mut c, 0x225, a, 0, 0);
    assert_eq!(c.child_size(a), (640, 480));
    send(&mut c, 0x223, a, 0, 0);
    assert_eq!(c.child_size(a), (320, 480));
    send(&mut c, 0x221, a, 0, 0);
    assert_eq!(send(&mut c, 0x229, 0, 0, 0), b);
    assert_eq!(call(&mut c, Api::IsWindow, &[a], &mut host), 0);
    assert_eq!(call(&mut c, Api::GetParent, &[b], &mut host), 0x300);
    call(&mut c, Api::DefMDIChildProc, &[b, 16, 0, 0, 0], &mut host);
    assert_eq!(c.user.workspace.active, 0);
    assert_eq!(c.user.quit, None);
}

#[test]
fn drop_handle_lifetime_and_private_search() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    assert!(c.stage_drop("a.txt", vec![]).is_none());
    call(&mut c, Api::DragAcceptFiles, &[1, 1], &mut host);
    c.user.pointer = [30, 40];
    let h = c
        .stage_drop("/private/path/name.txt", b"abc".to_vec())
        .unwrap();
    assert_eq!(
        call(&mut c, Api::DragQueryFile, &[h, 65535, 0, 0, 0], &mut host),
        1
    );
    assert_eq!(
        call(&mut c, Api::DragQueryPoint, &[h, ds, 120], &mut host),
        1
    );
    assert_eq!(c.read_at((ds, 120), 2), Ok(40));
    assert_eq!(
        call(&mut c, Api::DragQueryFile, &[h, 0, ds, 144, 4], &mut host),
        3
    );
    assert_eq!(c.string((ds, 144)), Ok("C:\\"));
    call(&mut c, Api::DragQueryFile, &[h, 0, ds, 144, 32], &mut host);
    assert_eq!(c.string((ds, 144)), Ok(r"C:\DROP0001.TXT"));
    call(&mut c, Api::DragFinish, &[h], &mut host);
    assert_eq!(
        call(&mut c, Api::DragQueryFile, &[h, 65535, 0, 0, 0], &mut host),
        0
    );
    c.reg[0] = 0x1a00;
    c.reg[2] = 256;
    c.dos(&mut host).unwrap();
    c.buffer((ds, 180), 6).unwrap().copy_from_slice(b"*.txt\0");
    c.reg[0] = 0x4e00;
    c.reg[2] = 180;
    c.reg[1] = 0;
    c.dos(&mut host).unwrap();
    assert_eq!(c.string((ds, 286)), Ok("DROP0001.TXT"));
    assert_eq!(c.read_at((ds, 282), 0), Ok(3));
    c.reg[0] = 0x4f00;
    c.dos(&mut host).unwrap();
    assert_eq!(c.flags & 1, 1);
    c.reg[0] = 0x5900;
    c.dos(&mut host).unwrap();
    assert_eq!(c.reg[0], 18);
}

#[test]
fn version_calls_return_guest_pointers() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    let data = b"\x18\0\x04\0VS_VERSION_INFO\0\xbd\x04\xef\xfe";
    c.image.strings.push((0x8010, 1, data.to_vec()));
    c.buffer((ds, 128), 10)
        .unwrap()
        .copy_from_slice(b"APP.EXE\0\\\0");
    let n = call(
        &mut c,
        Api::GetFileVersionInfoSize,
        &[ds, 128, ds, 156],
        &mut host,
    );
    assert_eq!(n, 24);
    assert_eq!(
        call(
            &mut c,
            Api::GetFileVersionInfo,
            &[ds, 128, 0, 0, 0, n, ds, 200],
            &mut host
        ),
        1
    );
    assert_eq!(
        call(
            &mut c,
            Api::VerQueryValue,
            &[ds, 200, ds, 136, ds, 250, ds, 254],
            &mut host
        ),
        1
    );
    assert_eq!(c.read_at((ds, 250), 0), Ok(220));
    assert_eq!(c.read_at((ds, 250), 2), Ok(ds));
    assert_eq!(c.read_at((ds, 254), 0), Ok(4));
    assert_eq!(
        call(
            &mut c,
            Api::VerLanguageName,
            &[0x409, ds, 300, 8],
            &mut host
        ),
        7
    );
    assert_eq!(c.string((ds, 300)), Ok("English"));
}

mod phase8;
mod phase9;

#[test]
fn installed_package_files_are_private_snapshots() {
    let mut c = cpu();
    let mut host = Mock::default();
    c.drive.mount(
        "DEMO".into(),
        Default::default(),
        vec![
            ("HELP/MANUAL.TXT".into(), b"demo".to_vec()),
            ("../HOST".into(), vec![1]),
        ],
    );
    assert!(!c.drive.open("HELP/MANUAL.TXT", true, &mut host));
    assert!(!c.drive.open("../HOST", false, &mut host));
    assert!(c.drive.open("help/manual.txt", false, &mut host));
    assert_eq!(c.drive.seek(-2, 2, &mut host), Some(2));
    assert_eq!(c.drive.read(7, &mut host).unwrap(), b"mo");
    assert!(c.drive.close(&mut host));
}

#[test]
fn subclassed_control_can_query_original_caption() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    let h = c
        .add_child(Child::new(
            "Open".into(),
            (0, 0),
            7,
            1,
            "BUTTON",
            (0x1000, 0),
            [0, 0, 60, 20],
        ))
        .unwrap();
    let off = call(&mut c, Api::GetWindowLong, &[h, 0xfffc], &mut host);
    let proc = (c.reg[2], off);
    assert_eq!(c.invoke(proc, h, 0xd, 4, (ds, 128), &mut host), Ok(3));
    assert_eq!(c.string((ds, 128)), Ok("Ope"));
}

#[test]
fn list_selection_and_subclass_forwarding() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    let h = c
        .add_child(Child::new(
            String::new(),
            (0, 0),
            7,
            1,
            "LISTBOX",
            (0x1000, 8),
            [1, 2, 90, 48],
        ))
        .unwrap();
    c.buffer((ds, 32), 4).unwrap().copy_from_slice(b"a\x96c\0");
    for i in 0..3 {
        assert_eq!(
            call(&mut c, Api::SendMessage, &[h, 0x401, 0, ds, 32], &mut host),
            i
        );
    }
    assert_eq!(
        call(&mut c, Api::SendMessage, &[h, 0x40b, 0, 0, 0], &mut host),
        3
    );
    c.buffer((ds, 64), 5).unwrap().fill(0xff);
    assert_eq!(
        call(&mut c, Api::SendMessage, &[h, 0x40a, 0, ds, 64], &mut host),
        3
    );
    assert_eq!(c.buffer((ds, 64), 5).unwrap(), b"a\x96c\0\xff");
    call(&mut c, Api::SendMessage, &[h, 0x41c, 1, 2, 1], &mut host);
    assert_eq!(
        call(&mut c, Api::SendMessage, &[h, 0x411, 0, 0, 0], &mut host),
        2
    );
    let old = call(&mut c, Api::SetWindowLong, &[h, 0xfffc, 7, 12], &mut host);
    assert_eq!(c.reg[2], GATE);
    assert_eq!(
        call(
            &mut c,
            Api::CallWindowProc,
            &[GATE, old, h, 0x40c, 0, 0, 0],
            &mut host
        ),
        3
    );
}
#[test]
fn combo_popup_hit_and_selection() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    let h = c
        .add_child(Child::new(
            String::new(),
            (0, 0),
            7,
            1,
            "COMBOBOX",
            (0x1000, 3),
            [1, 2, 90, 18],
        ))
        .unwrap();
    c.buffer((ds, 32), 4).unwrap().copy_from_slice(b"abc\0");
    for i in 0..2 {
        assert_eq!(
            call(&mut c, Api::SendMessage, &[h, 0x403, 0, ds, 32], &mut host),
            i
        );
    }
    call(&mut c, Api::SendMessage, &[h, 0x40f, 1, 0, 0], &mut host);
    let [target, msg, wp, lo, hi] = c.child_event(0x201, 0, 15, 40);
    assert_eq!(target, h);
    call(
        &mut c,
        Api::SendMessage,
        &[target, msg, wp, hi, lo],
        &mut host,
    );
    assert_eq!(
        call(&mut c, Api::SendMessage, &[h, 0x407, 0, 0, 0], &mut host),
        1
    );
    assert_eq!(
        call(&mut c, Api::SendMessage, &[h, 0x417, 0, 0, 0], &mut host),
        0
    );
}
#[test]
fn toolbar_uses_bitmap_resource_and_guest_command() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    let dib = vec![12, 0, 0, 0, 1, 0, 1, 0, 1, 0, 24, 0, 3, 2, 1, 0];
    c.image.strings.push((0x8002, 42, dib));
    c.buffer((ds, 32), 12)
        .unwrap()
        .copy_from_slice(&[0, 0, 77, 0, 4, 0, 0, 0, 0, 0, 0, 0]);
    let h = call(
        &mut c,
        Api::CreateToolbar,
        &[1, 0x1000, 0, 9, 1, 1, 42, ds, 32, 1],
        &mut host,
    );
    assert_eq!(h, 0x400);
    assert!(matches!(&c.user.children[0].ops[1],Draw::Bitmap(_,_,1,p) if p==&[0x010203]));
    assert_eq!(c.child_event(0x202, 0, 10, 8), [1, 0x111, 77, 0, 0]);
}

#[test]
fn direct_child_text_survives_begin_paint_and_fonts_are_scoped() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    let h = c
        .add_child(Child::new(
            String::new(),
            (0, 0),
            2,
            1,
            "PANEL",
            (0x1000, 0),
            [1, 1, 200, 40],
        ))
        .unwrap();
    c.buffer((ds, 32), 5).unwrap().copy_from_slice(b"View\0");
    call(&mut c, Api::SendMessage, &[h, 0x30, 510, 0, 0], &mut host);
    call(&mut c, Api::GetDC, &[h], &mut host);
    call(&mut c, Api::TextOut, &[h, 2, 3, ds, 32, 4], &mut host);
    call(&mut c, Api::ReleaseDC, &[h, h], &mut host);
    call(&mut c, Api::BeginPaint, &[h, ds, 128], &mut host);
    call(&mut c, Api::EndPaint, &[h, ds, 128], &mut host);
    assert!(matches!(&c.user.children[0].ops[..],[Draw::FixedText(2,3,s,..)] if s=="View"));
    call(&mut c, Api::TextOut, &[1, 2, 3, ds, 32, 4], &mut host);
    assert!(matches!(c.graphics.ops.last(), Some(Draw::Text(..))));
}
#[test]
fn modal_focus_skips_noninteractive_controls() {
    let mut t = Template::popup(&[
        (1, "First".into()),
        (2, "Second".into()),
        (3, "Third".into()),
    ]);
    t.controls[0].visible = false;
    t.controls[1].enabled = false;
    t.focused = Some(1);
    assert_eq!(t.focus_index(), Some(2));
    t.controls[2].enabled = false;
    assert_eq!(t.focus_index(), None);
}

#[test]
fn popup_keeps_mouse_and_escape_out_of_background_list() {
    let mut c = cpu();
    let list = c
        .add_child(Child::new(
            String::new(),
            (0, 0),
            1,
            1,
            "LISTBOX",
            (0x1000, 0),
            [0, 0, 300, 280],
        ))
        .unwrap();
    c.user.focus = list;
    let form = c
        .add_child(Child::new(
            "Dialog".into(),
            (7, 2),
            0,
            1,
            "FORM",
            (0x90c0, 0),
            [80, 60, 150, 90],
        ))
        .unwrap();
    let cancel = c
        .add_child(Child::new(
            "Cancel".into(),
            (0, 0),
            2,
            form,
            "BUTTON",
            (0x5000, 0),
            [20, 30, 50, 24],
        ))
        .unwrap();
    assert_eq!(c.child_event(0x201, 1, 8, 8), [0; 5]);
    assert_eq!(c.child_event(0x100, 27, 0, 0), [form, 0x111, 2, cancel, 0]);
    c.user.children[(form - 0x400) as usize].visible = false;
    assert_eq!(c.child_event(0x201, 1, 8, 8)[0], list);
}

#[test]
fn installed_drive_roundtrips_two_handles_move_and_delete() {
    let fresh = || {
        let mut d = drive::Drive::default();
        d.mount(
            "APP".into(),
            Default::default(),
            vec![
                ("A.TXT".into(), b"abc".to_vec()),
                ("B.TXT".into(), b"def".to_vec()),
                ("C.TXT".into(), vec![42]),
            ],
        );
        d
    };
    let mut d = fresh();
    let mut host = Mock::default();
    assert!(d.open("A.TXT", false, &mut host));
    let src = d.handle;
    assert!(d.open(r"C:\COPY.TXT", true, &mut host));
    let dst = d.handle;
    assert!(d.select(src));
    let bytes = d.read(10, &mut host).unwrap();
    assert!(d.select(dst));
    assert_eq!(d.write(&bytes, &mut host), Some(3));
    assert!(d.close(&mut host));
    assert!(d.select(src) && d.close(&mut host));
    assert!(d.rename(r"APP\B.TXT", "MOVED.TXT".into()));
    assert!(d.delete(r"APP\C.TXT"));
    let raw = d.snapshot();
    let mut restored = fresh();
    assert!(restored.restore(&raw[..raw.len() - 1]).is_none());
    assert_eq!(restored.package.len(), 3);
    restored.restore(&raw).unwrap();
    assert_eq!(restored.files["COPY.TXT"], b"abc");
    assert_eq!(restored.files["MOVED.TXT"], b"def");
    assert_eq!(restored.package.len(), 1);
    assert_eq!(restored.package[r"APP\A.TXT"], b"abc");
    assert_eq!(restored.snapshot(), raw);
}

#[test]
fn secondary_local_heap_and_dgroup_boundary() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    c.image.stack_size = 32;
    call(&mut c, Api::InitTask, &[], &mut host);
    assert_eq!(c.read_at((ds, 14), 0), Ok(c.image.sp));
    let seg = call(&mut c, Api::GlobalAlloc, &[0, 0, 512], &mut host);
    assert_ne!(seg, 0);
    assert_eq!(call(&mut c, Api::LocalInit, &[seg, 32, 512], &mut host), 1);
    c.image.ds = seg;
    let ptr = call(&mut c, Api::LocalAlloc, &[0, 40], &mut host);
    assert_eq!(ptr, 32);
    assert_eq!(call(&mut c, Api::LocalAlloc, &[0, 512], &mut host), 0);
    c.image.ds = ds;
    assert_eq!(call(&mut c, Api::GlobalFree, &[seg], &mut host), 0);
}

#[test]
fn core_palette_and_logfont_roundtrip() {
    let mut c = cpu();
    let ds = c.image.ds;
    let mut h = Mock::default();
    c.buffer((ds, 128), 18)
        .unwrap()
        .copy_from_slice(&[12, 0, 0, 0, 2, 0, 1, 0, 1, 0, 1, 0, 0, 0, 0, 1, 2, 3]);
    c.buffer((ds, 160), 4)
        .unwrap()
        .copy_from_slice(&[128, 0, 0, 0]);
    let bitmap = call(
        &mut c,
        Api::CreateDIBitmap,
        &[1, ds, 128, 0, 4, ds, 160, ds, 128, 0],
        &mut h,
    );
    assert_eq!(
        c.graphics.bitmaps[(bitmap - 600) as usize]
            .as_ref()
            .unwrap()
            .1,
        [0x030201, 0]
    );
    let mut font = [0u8; 50];
    font[0] = 13;
    font[18..25].copy_from_slice(b"Courier");
    c.buffer((ds, 128), 50).unwrap().copy_from_slice(&font);
    let id = call(&mut c, Api::CreateFontIndirect, &[ds, 128], &mut h);
    assert_eq!(call(&mut c, Api::GetObject, &[id, 50, ds, 200], &mut h), 50);
    assert_eq!(c.buffer((ds, 200), 50).unwrap(), font);
}

#[test]
fn duplicate_descriptors_share_position_and_close_independently() {
    let mut d = drive::Drive::default();
    let mut h = Mock::default();
    assert!(d.open("~WRF0001.tmp", true, &mut h));
    let original = d.handle;
    let alias = d.duplicate(original).unwrap();
    assert!(d.select(alias));
    assert_eq!(d.write(b"abc", &mut h), Some(3));
    assert!(d.select(original));
    assert_eq!(d.seek(0, 1, &mut h), Some(3));
    assert!(d.close(&mut h));
    assert!(!d.select(original));
    assert!(d.select(alias));
    assert_eq!(d.seek(0, 0, &mut h), Some(0));
    assert_eq!(d.read(3, &mut h).unwrap(), b"abc");
    assert!(d.close(&mut h));
    assert!(!d.select(alias));
}

#[test]
fn destroyed_popup_releases_nested_dcs_back_to_document() {
    let mut c = cpu();
    let mut add = |class: &str| {
        c.add_child(Child::new(
            String::new(),
            (0, 0),
            0,
            1,
            class,
            (0, 0),
            [0, 0, 50, 30],
        ))
        .unwrap()
    };
    let doc = add("Document");
    let tip = add("Popup");
    c.begin_dc(doc, false).unwrap();
    c.graphics
        .ops
        .push(Draw::Text(1, 2, "sample".into(), 12, 0));
    c.begin_dc(tip, false).unwrap();
    c.begin_dc(tip, false).unwrap();
    assert!(c.surface_ops(None).is_empty());
    assert!(
        matches!(c.surface_ops(Some((doc-0x400) as usize)),[Draw::Text(_,_,s,..)] if s=="sample")
    );
    assert!(c.surface_ops(Some((tip - 0x400) as usize)).is_empty());
    assert_eq!(
        call(&mut c, Api::DestroyWindow, &[tip], &mut Mock::default()),
        1
    );
    assert_eq!(c.graphics.active_child(), Some((doc - 0x400) as usize));
    assert!(matches!(c.graphics.ops.as_slice(),[Draw::Text(_,_,s,..)] if s=="sample"));
}

#[test]
fn child_from_point_uses_parent_coordinates_and_immediate_z_order() {
    let mut c = cpu();
    let mut add = |parent, style, rect| {
        c.add_child(Child::new(
            String::new(),
            (0, 0),
            0,
            parent,
            "Panel",
            (style, 0),
            rect,
        ))
        .unwrap()
    };
    let panel = add(1, 0x5000, [90, 60, 100, 40]);
    let back = add(panel, 0x5000, [5, 3, 40, 20]);
    let front = add(panel, 0x4800, [5, 3, 40, 20]);
    add(front, 0x5000, [0, 0, 40, 20]);
    let hit = |c: &mut Cpu, x, y| {
        call(
            c,
            Api::ChildWindowFromPoint,
            &[panel, y, x],
            &mut Mock::default(),
        )
    };
    assert_eq!(hit(&mut c, 5, 3), front);
    assert_eq!(hit(&mut c, 45, 3), panel);
    assert_eq!(hit(&mut c, 100, 3), 0);
    assert_eq!(hit(&mut c, 0, 65535), 0);
    c.user.children[(front - 0x400) as usize].destroyed = true;
    assert_eq!(hit(&mut c, 5, 3), back);
}

#[test]
fn fill_region_uses_supplied_brush_and_bounds() {
    let mut c = cpu();
    let mut host = Mock::default();
    let region = call(&mut c, Api::CreateRectRgn, &[3, 4, 16, 19], &mut host);
    assert_eq!(call(&mut c, Api::FillRgn, &[1, region, 504], &mut host), 1);
    assert_eq!(c.graphics.ops.last(), Some(&Draw::Rect(3, 4, 16, 19, 0, 0)));
}

#[test]
fn checkpoint_is_atomic_at_host_boundary_and_retries_failed_writes() {
    #[derive(Default)]
    struct Storage {
        fail: bool,
        saves: Vec<Vec<u8>>,
    }
    impl Host for Storage {
        fn message(&mut self, _: &str, _: &str) -> Result<u16> {
            unreachable!()
        }
        fn save_drive(&mut self, data: Vec<u8>) -> Result<()> {
            if self.fail {
                return Err(Error::Limit);
            }
            self.saves.push(data);
            Ok(())
        }
    }
    let mut d = drive::Drive::default();
    d.registered = true;
    let mut h = Storage::default();
    assert!(d.open(r"TEMP\WORK.TMP", true, &mut h));
    assert_eq!(d.write(b"scratch", &mut h), Some(7));
    assert!(d.close(&mut h));
    d.checkpoint(&mut h).unwrap();
    assert!(h.saves.is_empty());
    assert!(d.rename(r"TEMP\WORK.TMP", "TEST.DOC".into()));
    d.checkpoint(&mut h).unwrap();
    d.checkpoint(&mut h).unwrap();
    assert_eq!(h.saves.len(), 1);
    assert!(d.open("TEST.DOC", true, &mut h));
    assert_eq!(d.write(b"new", &mut h), Some(3));
    h.fail = true;
    assert_eq!(d.checkpoint(&mut h), Err(Error::Limit));
    h.fail = false;
    d.checkpoint(&mut h).unwrap();
    let mut restored = drive::Drive::default();
    for (image, text) in h.saves.iter().zip([b"scratch".as_slice(), b"new"]) {
        restored.restore(image).unwrap();
        assert_eq!(restored.files["TEST.DOC"], text);
    }
    assert_eq!(h.saves.len(), 2);
}
