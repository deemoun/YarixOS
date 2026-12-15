// Every call goes through the actual Pascal dispatcher and checks SP.
use super::*;
use Api::*;
fn words(c: &mut Cpu, ptr: (u16, u16), data: &[u16]) {
    for (dst, w) in c
        .buffer(ptr, data.len() * 2)
        .unwrap()
        .chunks_exact_mut(2)
        .zip(data)
    {
        dst.copy_from_slice(&w.to_le_bytes())
    }
}
#[test]
fn private_memory() {
    let mut c = cpu();
    let mut m = Mock::default();
    let ds = c.image.ds;
    let h = call(&mut c, LocalAlloc, &[2, 24], &mut m);
    let p = c.local_addr(h).unwrap();
    assert_eq!(call(&mut c, LocalHandle, &[p], &mut m), h);
    assert!(call(&mut c, LocalShrink, &[ds, 24], &mut m) >= 24);
    call(&mut c, SetSwapAreaSize, &[8], &mut m);
    assert_eq!(call(&mut c, SetSwapAreaSize, &[0], &mut m), 8);
    let a = call(&mut c, DirectResAlloc, &[ds, 16, 128], &mut m);
    assert_ne!(a, 0);
    let alias = call(&mut c, AllocSelector, &[a], &mut m);
    assert_ne!(alias, 0);
    assert_eq!(call(&mut c, LongPtrAdd, &[alias, 0, 0, 16], &mut m), 1);
    words(&mut c, (alias, 0), &[0xcafe]);
    assert_eq!(c.read_at((a, 16), 0), Ok(0xcafe));
    assert_eq!(call(&mut c, GetInstanceData, &[a, 16, 2], &mut m), 2);
    assert_eq!(c.read_at((ds, 16), 0), Ok(0xcafe));
    assert_eq!(call(&mut c, FreeSelector, &[alias], &mut m), 0);
    assert!(c.seg(alias).is_err());
    let d = call(&mut c, GlobalDOSAlloc, &[0, 400], &mut m);
    let par = c.reg[2];
    let e = call(&mut c, GlobalDOSAlloc, &[0, 16], &mut m);
    assert!(c.reg[2] >= par + 25);
    assert_ne!(d, e);
    assert_eq!(call(&mut c, GlobalDOSFree, &[d], &mut m), 0);
    assert_eq!(call(&mut c, GlobalDOSFree, &[d], &mut m), d);
    c.put_string((ds, 64), 40, "\"App Name.exe\" data").unwrap();
    assert_eq!(call(&mut c, WinExec, &[ds, 64, 1], &mut m), 2);
    let ip = c.image.ip;
    call(&mut c, Catch, &[ds, 128], &mut m);
    c.image.ip = 0x7777;
    assert_eq!(call(&mut c, Throw, &[ds, 128, 42], &mut m), 42);
    assert_eq!(c.image.ip, ip);
}
#[test]
fn keyboard_dialog_and_viewer() {
    let mut c = cpu();
    let mut m = Mock::default();
    let ds = c.image.ds;
    let a = call(&mut c, GlobalAlloc, &[0, 0, 512], &mut m);
    c.buffer((a, 65), 1).unwrap()[0] = 129;
    call(&mut c, SetKeyboardState, &[a, 0], &mut m);
    call(&mut c, GetKeyboardState, &[a, 256], &mut m);
    assert_eq!(c.read_at((a, 321), 0), Ok(129));
    assert_eq!(call(&mut c, GetKeyState, &[65], &mut m), 0x8001);
    c.user.frame = true;
    c.user.last_time = 0x12345678;
    assert_eq!(call(&mut c, GetMessageTime, &[], &mut m), 0x5678);
    assert_eq!(c.reg[2], 0x1234);
    assert_eq!(call(&mut c, WindowFromPoint, &[20, 10], &mut m), 1);
    assert_eq!(call(&mut c, WindowFromPoint, &[0xffff, 10], &mut m), 0);
    call(&mut c, SetScrollRange, &[1, 0, 7, 33, 0], &mut m);
    call(&mut c, GetScrollRange, &[1, 0, ds, 32, ds, 34], &mut m);
    assert_eq!(c.read_at((ds, 32), 2), Ok(33));
    call(&mut c, CalcChildScroll, &[1, 3], &mut m);
    call(&mut c, FlashWindow, &[1, 1], &mut m);
    call(&mut c, InvalidateRgn, &[1, 0, 1], &mut m);
    assert_eq!(
        call(
            &mut c,
            ScrollWindowEx,
            &[1, 0, 3, 0, 0, 0, 0, 0, ds, 48, 2],
            &mut m
        ),
        2
    );
    assert_eq!(c.read_at((ds, 48), 6), Ok(3));
    assert_eq!(call(&mut c, CallMsgFilter, &[ds, 32, 1], &mut m), 0);
    assert_eq!(call(&mut c, DragObject, &[1, 1, 0, 0, 0, 0], &mut m), 0);
    c.put_string((ds, 40), 32, "example").unwrap();
    let fmt = call(&mut c, RegisterClipboardFormat, &[ds, 40], &mut m);
    assert_eq!(
        call(&mut c, GetClipboardFormatName, &[fmt, ds, 60, 5], &mut m),
        4
    );
    assert_eq!(c.string((ds, 60)), Ok("exam"));
    assert_eq!(call(&mut c, SetClipboardViewer, &[1], &mut m), 0);
    assert_eq!(call(&mut c, SetClipboardViewer, &[4], &mut m), 1);
    assert_eq!(call(&mut c, ChangeClipboardChain, &[4, 1], &mut m), 1);
    c.user.dialog = Some(Template::popup(&[(1, "A".into()), (2, "B".into())]));
    assert_eq!(call(&mut c, GetDlgCtrlID, &[4], &mut m), 100);
    assert_eq!(call(&mut c, GetNextDlgTabItem, &[3, 4, 1], &mut m), 5);
    c.drive.files.insert("ONE.TXT".into(), vec![0]);
    c.put_string((ds, 40), 32, "*.TXT").unwrap();
    assert_eq!(call(&mut c, DlgDirList, &[3, ds, 40, 100, 0, 0], &mut m), 1);
    assert_eq!(call(&mut c, DlgDirSelect, &[3, ds, 60, 100], &mut m), 0);
    assert_eq!(c.string((ds, 60)), Ok("ONE.TXT"));
    assert_eq!(
        call(&mut c, DialogBoxIndirect, &[ds, 0, 1, 0, 0], &mut m),
        65535
    );
    assert_eq!(
        call(&mut c, CreateDialogIndirect, &[ds, 0, 0, 1, 0, 0], &mut m),
        0
    );
}
#[test]
fn serial_and_redirector() {
    let mut c = cpu();
    let ds = c.image.ds;
    let mut m = Mock::default();
    c.put_string((ds, 16), 16, "COM1:").unwrap();
    assert_eq!(call(&mut c, OpenComm, &[ds, 16, 16, 16], &mut m), 65535);
    c.put_string((ds, 16), 16, "LOOP:").unwrap();
    assert_eq!(call(&mut c, OpenComm, &[ds, 16, 16, 16], &mut m), 0);
    call(&mut c, GetCommState, &[0, ds, 40], &mut m);
    assert_eq!(call(&mut c, SetCommState, &[ds, 40], &mut m), 0);
    call(&mut c, SetCommEventMask, &[0, 1], &mut m);
    let events = c.reg[2];
    call(&mut c, SetCommBreak, &[0], &mut m);
    assert_eq!(call(&mut c, WriteComm, &[0, ds, 16, 6], &mut m), 0);
    call(&mut c, ClearCommBreak, &[0], &mut m);
    assert_eq!(call(&mut c, WriteComm, &[0, ds, 16, 6], &mut m), 6);
    assert_eq!(c.read_at((events, 0), 0), Ok(1));
    call(&mut c, GetCommError, &[0, ds, 80], &mut m);
    assert_eq!(c.read_at((ds, 80), 1), Ok(6));
    assert_eq!(call(&mut c, ReadComm, &[0, ds, 90, 12], &mut m), 6);
    assert_eq!(c.string((ds, 90)), Ok("LOOP:"));
    call(&mut c, FlushComm, &[0, 1], &mut m);
    call(&mut c, EscapeCommFunction, &[0, 7], &mut m);
    call(&mut c, CloseComm, &[0], &mut m);
    for (api, n) in [
        (WNetBrowseDialog, 4),
        (WNetAddConnection, 6),
        (WNetCancelConnection, 3),
        (WNetRestoreConnection, 3),
        (WNetConnectDialog, 2),
        (WNetDisconnectDialog, 2),
        (WNetConnectionDialog, 2),
        (WNetPropertyDialog, 6),
        (WNetDirectoryNotify, 4),
        (WNetGetPropertyText, 8),
    ] {
        assert_eq!(call(&mut c, api, &[0; 8][..n], &mut m), 1)
    }
    assert_eq!(call(&mut c, WNetErrorText, &[1, ds, 100, 64], &mut m), 0);
    assert_eq!(
        call(&mut c, WNetGetDirectoryType, &[ds, 16, ds, 32], &mut m),
        0
    );
}
#[test]
fn region_and_drawing() {
    let mut c = cpu();
    let ds = c.image.ds;
    let mut m = Mock::default();
    words(&mut c, (ds, 32), &[0, 0, 20, 0, 20, 20, 0, 20]);
    let a = call(&mut c, CreatePolygonRgn, &[ds, 32, 4, 1], &mut m);
    let b = call(&mut c, CreateRectRgn, &[4, 4, 16, 16], &mut m);
    assert_eq!(call(&mut c, CombineRgn, &[a, a, b, 4], &mut m), 3);
    call(&mut c, SelectClipRgn, &[1, a], &mut m);
    for (x, want) in [(5, 0), (2, 1)] {
        words(&mut c, (ds, 60), &[x, 6, x + 1, 8]);
        assert_eq!(call(&mut c, RectVisible, &[1, ds, 60], &mut m), want)
    }
    words(&mut c, (ds, 64), &[0, 4, 4, 2, 0x101, 0, 0]);
    assert_ne!(call(&mut c, CreateBitmapIndirect, &[ds, 64], &mut m), 0);
    call(&mut c, SetTextAlign, &[1, 6], &mut m);
    assert_eq!(call(&mut c, GetTextAlign, &[1], &mut m), 6);
    call(&mut c, GetCharABCWidths, &[1, 65, 66, ds, 96], &mut m);
    assert!(c.read_at((ds, 96), 2).unwrap() > 0);
    c.put_string((ds, 48), 16, "a\tb").unwrap();
    assert!(
        call(
            &mut c,
            TabbedTextOut,
            &[1, 0, 0, ds, 48, 3, 0, 0, 0, 0],
            &mut m
        ) > 40
    );
    assert_eq!(
        call(
            &mut c,
            GrayString,
            &[1, 0, 0, 0, ds, 48, 1, 1, 2, 0, 0],
            &mut m
        ),
        1
    );
    assert_eq!(call(&mut c, Escape, &[1, 12, 0, 0, 0, ds, 32], &mut m), 1);
    let cs = c.image.cs;
    c.image.segments[(cs >> 3) as usize - 1].bytes = vec![0xff, 6, 100, 0, 0xca, 8, 0];
    words(&mut c, (ds, 100), &[0]);
    assert_eq!(call(&mut c, LineDDA, &[2, 0, 8, 4, cs, 0, 0, 0], &mut m), 1);
    assert_eq!(c.read_at((ds, 100), 0), Ok(6));
}
#[test]
fn metafile_round_trip() {
    let mut c = cpu();
    let mut m = Mock::default();
    let h = call(&mut c, GlobalAlloc, &[0, 0, 64], &mut m);
    assert_eq!(call(&mut c, SetMetaFileBits, &[h], &mut m), 0);
    words(
        &mut c,
        (h, 0),
        &[
            1, 9, 0x300, 22, 0, 0, 5, 0, 0, 5, 0, 0x214, 3, 1, 5, 0, 0x213, 7, 8, 3, 0, 0,
        ],
    );
    let mf = call(&mut c, SetMetaFileBits, &[h], &mut m);
    assert_ne!(mf, 0);
    let copy = call(&mut c, CopyMetaFile, &[mf, 0, 0], &mut m);
    assert_ne!(copy, mf);
    assert_eq!(call(&mut c, DeleteMetaFile, &[mf], &mut m), 1);
    assert_eq!(call(&mut c, PlayMetaFile, &[1, copy], &mut m), 1);
    assert!(matches!(
        c.graphics.ops.last(),
        Some(Draw::Line(1, 3, 8, 7, _))
    ));
    assert_eq!(
        call(&mut c, PlayMetaFileRecord, &[1, 0, 0, h, 18, 0], &mut m),
        1
    );
    let cs = c.image.cs;
    c.image.segments[(cs >> 3) as usize - 1].bytes = vec![0xb8, 1, 0, 0xca, 16, 0];
    assert_eq!(
        call(&mut c, EnumMetaFile, &[1, copy, cs, 0, 0, 0], &mut m),
        1
    );
}
#[test]
fn menu_and_icon_handles() {
    let mut c = cpu();
    let ds = c.image.ds;
    let mut m = Mock::default();
    let root = call(&mut c, CreateMenu, &[], &mut m);
    c.put_string((ds, 24), 20, "Launch").unwrap();
    call(&mut c, AppendMenu, &[root, 0, 51, ds, 24], &mut m);
    assert_eq!(
        call(&mut c, GetMenuString, &[root, 0, ds, 64, 12, 0x400], &mut m),
        6
    );
    assert_eq!(c.string((ds, 64)), Ok("Launch"));
    assert_eq!(call(&mut c, HiliteMenuItem, &[1, root, 51, 128], &mut m), 1);
    assert_eq!(
        call(&mut c, GetMenuState, &[root, 51, 0], &mut m) & 128,
        128
    );
    struct Pick;
    impl Host for Pick {
        fn modal(&mut self, t: &mut Template) -> Result<u16> {
            assert_eq!(t.controls[0].text, "Launch");
            Ok(t.controls[0].id)
        }
        fn message(&mut self, _: &str, _: &str) -> Result<u16> {
            panic!()
        }
    }
    let sp = c.reg[4];
    for v in [root, 256, 12, 15, 0, 1, 0, 0] {
        c.push(v).unwrap()
    }
    assert_eq!(c.visual(TrackPopupMenu, &mut Pick), Ok(51));
    assert_eq!(c.reg[4], sp);
    let raw = call(&mut c, GlobalAlloc, &[0, 0, 744], &mut m);
    words(&mut c, (raw, 0), &[40, 0, 32, 0, 64, 0, 1, 4]);
    let h = call(&mut c, LoadIconHandler, &[raw, 1], &mut m);
    assert_ne!(h, 0);
    let copy = call(&mut c, CopyIcon, &[ds, h], &mut m);
    assert_ne!(copy, 0);
    assert_ne!(copy, h);
    assert_eq!(call(&mut c, DestroyIcon, &[h], &mut m), 1);
    assert!(c.icon_bytes(copy).is_some());
    assert_eq!(
        call(&mut c, GetInternalIconHeader, &[raw, 0, ds, 32], &mut m),
        1
    );
    assert_eq!(
        call(&mut c, DumpIcon, &[raw, 0, ds, 32, ds, 80, ds, 84], &mut m),
        512
    );
    assert_eq!(c.read_at((ds, 80), 0), Ok(616));
    assert_eq!(c.read_at((ds, 84), 0), Ok(104));
}

#[test]
fn indirect_template_calls_guest_dialog_procedure() {
    let mut c = cpu();
    let mut host = Mock::default();
    let ds = c.image.ds;
    let cs = c.image.cs;
    let sample = Image::load(include_bytes!(
        "../../../../../assets/examples/w16/phase4.exe"
    ))
    .unwrap();
    let bytes = &sample.strings[0].2;
    let h = call(&mut c, GlobalAlloc, &[0, 0, bytes.len() as u16], &mut host);
    c.buffer((h, 0), bytes.len())
        .unwrap()
        .copy_from_slice(bytes);
    // Increment the counter for each guest callback, then return FALSE.
    words(&mut c, (ds, 100), &[0]);
    c.image.segments[(cs >> 3) as usize - 1].bytes = vec![0xff, 6, 100, 0, 0x31, 0xc0, 0xca, 10, 0];
    assert_eq!(
        call(
            &mut c,
            CreateDialogIndirect,
            &[ds, h, 0, 1, cs, 0],
            &mut host
        ),
        0x500
    );
    assert_eq!(c.read_at((ds, 100), 0), Ok(1));
    struct Cancel;
    impl Host for Cancel {
        fn modal(&mut self, t: &mut Template) -> Result<u16> {
            assert_eq!(t.title, "W16Run sample");
            Ok(2)
        }
        fn message(&mut self, _: &str, _: &str) -> Result<u16> {
            panic!()
        }
    }
    let sp = c.reg[4];
    for v in [ds, h, 1, cs, 0] {
        c.push(v).unwrap()
    }
    assert_eq!(c.dialog_call(DialogBoxIndirect, &mut Cancel), Ok(2));
    assert_eq!(c.reg[4], sp);
    assert_eq!(c.read_at((ds, 100), 0), Ok(3));
}
