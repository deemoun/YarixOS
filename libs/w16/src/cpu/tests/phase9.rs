use super::*;
use Api::*;
#[test]
fn phase9_pascal_stack_and_exports() {
    let cases: &[(&[u8], u16, &[u8], usize)] = &[
        (b"OLECLI", 2, b"OLEDELETE", 2),
        (b"OLECLI", 3, b"OLESAVETOSTREAM", 4),
        (b"OLECLI", 4, b"OLELOADFROMSTREAM", 12),
        (b"OLECLI", 6, b"OLECLONE", 10),
        (b"OLECLI", 13, b"OLECOPYTOCLIPBOARD", 2),
        (b"OLECLI", 14, b"OLEQUERYTYPE", 4),
        (b"OLECLI", 15, b"OLESETHOSTNAMES", 6),
        (b"OLECLI", 18, b"OLEQUERYBOUNDS", 4),
        (b"OLECLI", 19, b"OLEDRAW", 8),
        (b"OLECLI", 20, b"OLEQUERYOPEN", 2),
        (b"OLECLI", 21, b"OLEACTIVATE", 8),
        (b"OLECLI", 22, b"OLEUPDATE", 2),
        (b"OLECLI", 25, b"OLESETLINKUPDATEOPTIONS", 3),
        (b"OLECLI", 27, b"OLECLOSE", 2),
        (b"OLECLI", 29, b"OLESETDATA", 4),
        (b"OLECLI", 32, b"OLEOBJECTCONVERT", 12),
        (b"OLECLI", 35, b"OLEQUERYRELEASESTATUS", 2),
        (b"OLECLI", 36, b"OLEQUERYRELEASEERROR", 2),
        (b"OLECLI", 37, b"OLEQUERYRELEASEMETHOD", 2),
        (b"OLECLI", 38, b"OLECREATEFROMFILE", 16),
        (b"OLECLI", 39, b"OLECREATELINKFROMFILE", 18),
        (b"OLECLI", 40, b"OLERELEASE", 2),
        (b"OLECLI", 23, b"OLERECONNECT", 2),
        (b"OLECLI", 34, b"OLECREATE", 14),
        (b"OLECLI", 46, b"OLERENAME", 4),
        (b"OLECLI", 16, b"OLESETTARGETDEVICE", 3),
        (b"OLECLI", 26, b"OLEENUMFORMATS", 3),
        (b"OLECLI", 56, b"OLEQUERYSIZE", 4),
        (b"MMSYSTEM", 505, b"WAVEINCLOSE", 1),
        (b"MMSYSTEM", 506, b"WAVEINPREPAREHEADER", 4),
        (b"MMSYSTEM", 507, b"WAVEINUNPREPAREHEADER", 4),
        (b"MMSYSTEM", 508, b"WAVEINADDBUFFER", 4),
        (b"MMSYSTEM", 509, b"WAVEINSTART", 1),
        (b"MMSYSTEM", 511, b"WAVEINRESET", 1),
        (b"MMSYSTEM", 512, b"WAVEINGETPOSITION", 4),
        (b"MMSYSTEM", 1210, b"MMIOOPEN", 6),
        (b"MMSYSTEM", 1211, b"MMIOCLOSE", 2),
        (b"MMSYSTEM", 1212, b"MMIOREAD", 5),
        (b"MMSYSTEM", 1213, b"MMIOWRITE", 5),
        (b"MMSYSTEM", 1215, b"MMIOGETINFO", 4),
        (b"MMSYSTEM", 1223, b"MMIODESCEND", 6),
        (b"MMSYSTEM", 1224, b"MMIOASCEND", 4),
        (b"MMSYSTEM", 1225, b"MMIOCREATECHUNK", 4),
        (b"SHELL", 3, b"REGCLOSEKEY", 2),
        (b"SHELL", 34, b"EXTRACTICON", 4),
        (b"SHELL", 36, b"EXTRACTASSOCIATEDICON", 5),
        (b"SHELL", 2, b"REGCREATEKEY", 6),
        (b"SHELL", 4, b"REGDELETEKEY", 4),
        (b"SHELL", 21, b"FINDEXECUTABLE", 6),
        (b"SHELL", 38, b"FINDENVIRONMENTSTRING", 2),
        (b"SHELL", 39, b"INTERNALEXTRACTICON", 5),
        (b"DDEML", 7, b"DDECONNECT", 8),
        (b"DDEML", 8, b"DDEDISCONNECT", 2),
        (b"DDEML", 11, b"DDECLIENTTRANSACTION", 14),
        (b"DDEML", 14, b"DDECREATEDATAHANDLE", 12),
        (b"DDEML", 16, b"DDEGETDATA", 8),
        (b"DDEML", 9, b"DDEQUERYCONVINFO", 6),
        (b"DDEML", 10, b"DDESETUSERHANDLE", 6),
        (b"DDEML", 17, b"DDEACCESSDATA", 4),
        (b"DDEML", 18, b"DDEUNACCESSDATA", 2),
        (b"DDEML", 19, b"DDEFREEDATAHANDLE", 2),
        (b"DDEML", 24, b"DDEKEEPSTRINGHANDLE", 4),
        (b"NDDEAPI", 100, b"NDDESHAREADD", 7),
        (b"NDDEAPI", 101, b"NDDESHAREDEL", 5),
        (b"NDDEAPI", 103, b"NDDESHAREGETINFO", 13),
        (b"NDDEAPI", 104, b"NDDESHARESETINFO", 10),
        (b"NDDEAPI", 109, b"NDDEISVALIDSHARENAME", 2),
        (b"NDDEAPI", 110, b"NDDEISVALIDPASSWORD", 2),
        (b"NDDEAPI", 111, b"NDDEISVALIDTOPIC", 2),
        (b"NDDEAPI", 114, b"NDDEGETWINDOW", 0),
        (b"NDDEAPI", 115, b"NDDEISSHARINGALLOWED", 0),
        (b"SOUND", 1, b"OPENSOUND", 0),
        (b"SOUND", 2, b"CLOSESOUND", 0),
        (b"SOUND", 4, b"SETVOICENOTE", 4),
        (b"SOUND", 5, b"SETVOICEACCENT", 5),
        (b"SOUND", 9, b"STARTSOUND", 0),
        (b"SOUND", 10, b"STOPSOUND", 0),
        (b"COMMCTRL", 2, b"MENUHELP", 9),
        (b"COMMCTRL", 8, b"CREATEMAPPEDBITMAP", 6),
        (b"TOOLHELP", 73, b"NOTIFYREGISTER", 4),
        (b"TOOLHELP", 74, b"NOTIFYUNREGISTER", 1),
        (b"KEYBOARD", 133, b"GETKEYNAMETEXT", 5),
        (b"COMMDLG", 5, b"CHOOSECOLOR", 2),
    ];
    assert_eq!(cases.len(), 83);
    for &(module, ordinal, name, n) in cases {
        let mut c = cpu();
        let id = crate::resolve(module, ordinal, None).unwrap();
        assert_eq!(Some(id), crate::resolve(module, 0, Some(name)));
        let mut args = [0; 18];
        if matches!(
            API[id].3,
            ChooseColor | FindExecutable | FindEnvironmentString
        ) {
            args[..2].copy_from_slice(&[c.image.ds, 128]);
        }
        for &v in &args[..n] {
            c.push(v).unwrap()
        }
        let result = c.api(id as u16, &mut Mock::default());
        assert!(result.is_ok(), "{module:?} #{ordinal} {result:?}");
        assert_eq!(c.reg[4], c.image.sp, "{module:?} #{ordinal}");
    }
}

#[test]
fn riff_round_trip_with_padding() {
    let mut c = cpu();
    let mut m = Mock::default();
    let s = call(&mut c, GlobalAlloc, &[0, 0, 2048], &mut m);
    c.put_string((s, 16), 16, "tone.wav").unwrap();
    c.buffer((s, 48), 4).unwrap().copy_from_slice(b"WAVE");
    c.buffer((s, 64), 4).unwrap().copy_from_slice(b"data");
    c.buffer((s, 96), 3).unwrap().copy_from_slice(b"abc");
    let h = call(&mut c, MmioOpen, &[s, 16, 0, 0, 0, 0x1002], &mut m);
    assert_ne!(h, 0);
    for (p, f) in [(40, 32), (64, 0)] {
        assert_eq!(call(&mut c, MmioCreateChunk, &[h, s, p, f], &mut m), 0);
    }
    assert_eq!(call(&mut c, MmioWrite, &[h, s, 96, 0, 3], &mut m), 3);
    for p in [64, 40] {
        assert_eq!(call(&mut c, MmioAscend, &[h, s, p, 0], &mut m), 0);
    }
    assert_eq!(call(&mut c, MmioClose, &[h, 0], &mut m), 0);
    let h = call(&mut c, MmioOpen, &[s, 16, 0, 0, 0, 0], &mut m);
    assert_ne!(h, 0);
    assert_eq!(call(&mut c, MmioDescend, &[h, s, 40, 0, 0, 32], &mut m), 0);
    assert_eq!(call(&mut c, MmioDescend, &[h, s, 64, s, 40, 16], &mut m), 0);
    assert_eq!(c.read_at((s, 68), 0).unwrap(), 3);
    assert_eq!(call(&mut c, MmioRead, &[h, s, 104, 0, 4], &mut m), 4);
    assert_eq!(c.buffer((s, 104), 4).unwrap(), b"abc\0");
}
#[test]
fn voice_output_and_missing_input() {
    #[derive(Default)]
    struct Audio(Vec<i16>);
    impl Host for Audio {
        fn message(&mut self, _: &str, _: &str) -> Result<u16> {
            Ok(1)
        }
        fn audio_available(&self) -> bool {
            true
        }
        fn audio_submit(&mut self, v: Vec<i16>, _: bool) -> bool {
            self.0 = v;
            true
        }
    }
    let mut m = Audio::default();
    let mut c = cpu();
    assert_eq!(call(&mut c, OpenSound, &[], &mut m), 1);
    assert_eq!(
        call(&mut c, SetVoiceAccent, &[1, 120, 100, 0, 0], &mut m),
        0
    );
    assert_eq!(call(&mut c, SetVoiceNote, &[1, 48, 4, 0], &mut m), 0);
    assert_eq!(call(&mut c, StartSound, &[], &mut m), 0);
    assert_eq!(m.0.len(), 48000);
    assert!(m.0.iter().any(|v| *v > 0) && m.0.iter().any(|v| *v < 0));
    assert!(m.0.chunks_exact(2).all(|v| v[0] == v[1]));
    assert_eq!(call(&mut c, WaveInStart, &[1], &mut m), 5);
}
#[test]
fn registry_roundtrip() {
    let mut c = cpu();
    let mut m = Mock::default();
    let s = c.image.ds;
    c.put_string((s, 32), 16, ".fixture").unwrap();
    c.put_string((s, 56), 16, "test").unwrap();
    assert_eq!(call(&mut c, RegCreateKey, &[0, 1, s, 32, s, 8], &mut m), 0);
    let k = c.read_at((s, 8), 0).unwrap();
    assert_eq!(
        call(
            &mut c,
            RegSetValue,
            &[0, k, 0, 0, 0, 1, s, 56, 0, 5],
            &mut m
        ),
        0
    );
    c.buffer((s, 80), 4)
        .unwrap()
        .copy_from_slice(&16u32.to_le_bytes());
    assert_eq!(
        call(&mut c, RegQueryValue, &[0, k, 0, 0, s, 96, s, 80], &mut m),
        0
    );
    assert_eq!(c.string((s, 96)).unwrap(), "test");
    assert_eq!(call(&mut c, RegCloseKey, &[0, k], &mut m), 0);
    assert_eq!(call(&mut c, RegDeleteKey, &[0, 1, s, 32], &mut m), 0);
    assert_ne!(call(&mut c, RegOpenKey, &[0, 1, s, 32, s, 8], &mut m), 0);
}
#[test]
fn local_dde_conversation_and_data() {
    let mut c = cpu();
    let mut m = Mock::default();
    let s = c.image.ds;
    let cs = c.image.cs;
    // Accept connection callbacks and pop all 14 words.
    c.image.segments[0].bytes = vec![0xb8, 1, 0, 0x31, 0xd2, 0xca, 28, 0];
    c.buffer((s, 64), 4).unwrap().fill(0);
    assert_eq!(
        call(&mut c, DdeInitialize, &[s, 64, cs, 0, 0, 0, 0, 0], &mut m),
        0
    );
    c.put_string((s, 32), 16, "test").unwrap();
    let item = call(&mut c, DdeCreateStringHandle, &[0, 1, s, 32, 0], &mut m);
    assert_ne!(item, 0);
    let h = call(
        &mut c,
        DdeCreateDataHandle,
        &[0, 1, s, 32, 0, 4, 0, 1, 0, item, 1, 0],
        &mut m,
    );
    assert_ne!(h, 0);
    let hi = c.reg[2];
    let off = call(&mut c, DdeAccessData, &[hi, h, s, 80], &mut m);
    let seg = c.reg[2];
    assert_eq!(c.read_at((s, 80), 0).unwrap(), 5);
    assert_eq!(c.buffer((seg, off), 5).unwrap(), b"\0test");
    assert_eq!(call(&mut c, DdeUnaccessData, &[hi, h], &mut m), 1);
    assert_eq!(call(&mut c, DdeFreeDataHandle, &[hi, h], &mut m), 1);
    assert_ne!(
        call(&mut c, DdeNameService, &[0, 1, 0, item, 0, 0, 1], &mut m),
        0
    );
    let conv = call(&mut c, DdeConnect, &[0, 1, 0, item, 0, item, 0, 0], &mut m);
    assert_ne!(conv, 0);
    let hi = c.reg[2];
    assert_eq!(call(&mut c, DdeDisconnect, &[hi, conv], &mut m), 1);
}
#[test]
fn object_stream_and_document_lifetime() {
    let mut c = cpu();
    let mut m = Mock::default();
    let s = c.image.ds;
    let cs = c.image.cs;
    c.put_string((s, 32), 16, "Fixture").unwrap();
    c.put_string((s, 48), 16, "Test").unwrap();
    assert_eq!(
        call(
            &mut c,
            OleRegisterClientDoc,
            &[s, 32, s, 48, 0, 0, s, 8],
            &mut m
        ),
        0
    );
    assert_eq!(
        call(
            &mut c,
            OleCreate,
            &[0, 0, s, 32, 0, 0, 0, 256, s, 48, s, 16, 0, 0],
            &mut m
        ),
        0
    );
    let h = c.read_at((s, 16), 0).unwrap();
    let hi = c.read_at((s, 18), 0).unwrap();
    assert_eq!(call(&mut c, OleQuerySize, &[hi, h, s, 80], &mut m), 0);
    assert!(c.read_at((s, 80), 0).unwrap() > 20);
    // Put returns the count passed by the serializer.
    c.image.segments[0].bytes = vec![
        0x55, 0x8b, 0xec, 0x8b, 0x46, 6, 0x5d, 0x31, 0xd2, 0xca, 12, 0,
    ];
    c.buffer((s, 120), 4)
        .unwrap()
        .copy_from_slice(&[128, 0, s as u8, (s >> 8) as u8]);
    c.buffer((s, 132), 4)
        .unwrap()
        .copy_from_slice(&[0, 0, cs as u8, (cs >> 8) as u8]);
    assert_eq!(call(&mut c, OleSaveToStream, &[hi, h, s, 120], &mut m), 0);
    assert_eq!(
        call(
            &mut c,
            OleClone,
            &[hi, h, 0, 0, 0, 256, s, 48, s, 24],
            &mut m
        ),
        0
    );
    assert_ne!(c.read_at((s, 24), 0).unwrap(), h);
    assert_eq!(call(&mut c, OleRevokeClientDoc, &[0, 256], &mut m), 0);
    assert_ne!(call(&mut c, OleQuerySize, &[hi, h, s, 80], &mut m), 0);
}

#[test]
fn lookup_diagnostics_preserve_requested_target() {
    #[derive(Default)]
    struct Lookup(Vec<(Vec<u8>, u16, Vec<u8>, u16)>);
    impl Host for Lookup {
        fn message(&mut self, _: &str, _: &str) -> Result<u16> {
            Ok(1)
        }
        fn lookup_miss(
            &mut self,
            _: (u16, u16),
            module: &[u8],
            h: u16,
            sym: Option<&[u8]>,
            ordinal: u16,
        ) {
            self.0.push((
                module.to_vec(),
                h,
                sym.unwrap_or_default().to_vec(),
                ordinal,
            ));
        }
    }
    let mut c = cpu();
    let s = c.image.ds;
    let mut m = Lookup::default();
    c.put_string((s, 32), 32, r"C:\PRIVATE\EXTRA.DLL").unwrap();
    assert_eq!(call(&mut c, LoadLibrary, &[s, 32], &mut m), 0);
    c.put_string((s, 32), 32, "ProcessWriting").unwrap();
    assert_eq!(call(&mut c, GetProcAddress, &[0, s, 32], &mut m), 0);
    c.put_string((s, 32), 32, "USER").unwrap();
    let u = call(&mut c, GetModuleHandle, &[s, 32], &mut m);
    assert_eq!(call(&mut c, GetProcAddress, &[u, 0, 65534], &mut m), 0);
    assert_eq!(
        m.0,
        vec![
            (b"EXTRA".to_vec(), 0, vec![], 0),
            (vec![], 0, b"ProcessWriting".to_vec(), 0),
            (b"USER".to_vec(), u, vec![], 65534)
        ]
    );
}

#[test]
fn hook_chain_and_default_window_gate() {
    let mut c = cpu();
    let mut m = Mock::default();
    let cs = c.image.cs;
    let off = call(&mut c, SetWindowsHook, &[65535, cs, 16], &mut m);
    assert_eq!((c.reg[2], off), (GATE, DEFAULT_HOOK));
    let sp = c.reg[4];
    for arg in [0, 0, 0, 0] {
        c.push(arg).unwrap()
    }
    c.far(GATE, off, &mut m).unwrap();
    assert_eq!((c.reg[4], c.reg[0], c.reg[2]), (sp, 0, 0));
    let id = API
        .iter()
        .position(|v| matches!(v.3, DefWindowProc))
        .unwrap();
    assert_eq!(c.invoke((GATE, id as u16), 1, 1, 0, (0, 0), &mut m), Ok(0));
    assert_eq!(c.reg[4], sp);
}

#[test]
fn color_key_name_and_file_association() {
    struct Picker;
    impl Host for Picker {
        fn message(&mut self, _: &str, _: &str) -> Result<u16> {
            Ok(1)
        }
        fn modal(&mut self, d: &mut Template) -> Result<u16> {
            assert_eq!(d.title, "Choose color");
            Ok(d.controls.iter().find(|v| v.text == "Blue").unwrap().id)
        }
    }
    let mut c = cpu();
    let mut m = Picker;
    let s = call(&mut c, GlobalAlloc, &[0, 0, 512], &mut m);
    c.buffer((s, 0), 4)
        .unwrap()
        .copy_from_slice(&32u32.to_le_bytes());
    assert_eq!(call(&mut c, ChooseColor, &[s, 0], &mut m), 1);
    assert_eq!(c.buffer((s, 8), 4).unwrap(), &[0, 0, 255, 0]);
    assert_eq!(call(&mut c, GetKeyNameText, &[28, 0, s, 32, 16], &mut m), 5);
    assert_eq!(c.string((s, 32)).unwrap(), "Enter");
    c.put_string((s, 64), 32, "notes.txt").unwrap();
    assert!(call(&mut c, FindExecutable, &[s, 64, 0, 0, s, 100], &mut m) > 32);
    assert_eq!(c.string((s, 100)).unwrap(), "NOTEPAD.EXE");
}

#[test]
fn debug_listener_stops_after_unregister() {
    let mut c = cpu();
    let mut m = Mock::default();
    let s = c.image.ds;
    let cs = c.image.cs;
    // Set a marker in DGROUP and pop the notice code and data pointer.
    c.image.segments[0].bytes = vec![0xc7, 6, 120, 0, 42, 0, 0xca, 6, 0];
    c.put_string((s, 32), 16, "fixture").unwrap();
    assert_eq!(call(&mut c, NotifyRegister, &[0, cs, 0, 1], &mut m), 1);
    call(&mut c, OutputDebugString, &[s, 32], &mut m);
    assert_eq!(c.read_at((s, 120), 0).unwrap(), 42);
    assert_eq!(call(&mut c, NotifyUnregister, &[0], &mut m), 1);
    c.buffer((s, 120), 2).unwrap().fill(0);
    call(&mut c, OutputDebugString, &[s, 32], &mut m);
    assert_eq!(c.read_at((s, 120), 0).unwrap(), 0);
}
