use yarixos_w16::{Error, Host, Image};
const HELLO: &[u8] = include_bytes!("../../../assets/examples/w16/hello.exe");
const CHAIN: &[u8] = include_bytes!("../../../assets/examples/w16/chain.exe");
#[derive(Default)]
struct Desktop(usize);
impl Host for Desktop {
    fn message(&mut self, title: &str, text: &str) -> Result<u16, Error> {
        assert_eq!(title, "W16Run");
        assert_eq!(text, "Hello from 16-bit code!");
        self.0 += 1;
        Ok(1)
    }
}
#[test]
fn pascal_dialog() {
    let mut host = Desktop::default();
    let img = Image::load(HELLO).unwrap();
    assert_eq!(img.patches(), 2);
    assert_eq!(img.run(&mut host), Ok(0));
    assert_eq!(host.0, 1);
}
#[test]
fn named_chain() {
    let img = Image::load(CHAIN).unwrap();
    assert_eq!(img.patches(), 3);
    assert_eq!(img.run(&mut Desktop::default()), Ok(46));
}
#[test]
fn all_truncations() {
    for end in 0..HELLO.len() {
        assert!(Image::load(&HELLO[..end]).is_err());
    }
}
#[test]
fn reject_cycles_and_unknown_imports() {
    let mut file = CHAIN.to_vec();
    file[257..259].copy_from_slice(&1u16.to_le_bytes());
    assert_eq!(Image::load(&file).err(), Some(Error::Fixup));
    let mut file = HELLO.to_vec();
    file[128 + 92 + 9] = b'X';
    assert_eq!(
        Image::load(&file).err(),
        Some(Error::Import {
            module: 2,
            ordinal: Some(1)
        })
    );
}
#[test]
fn no_execution_of_unknown_opcode_or_data() {
    let mut file = HELLO.to_vec();
    file[256] = 0xf4;
    assert_eq!(
        Image::load(&file).unwrap().run(&mut Desktop::default()),
        Err(Error::Opcode(0xf4))
    );
    file[128 + 22] = 2;
    assert_eq!(Image::load(&file).err(), Some(Error::Address));
}

const EDIT: &[u8] = include_bytes!("../../../assets/examples/w16/edit.exe");
struct EditHost;
impl Host for EditHost {
    fn message(&mut self, _: &str, _: &str) -> Result<u16, Error> {
        panic!("unexpected dialog")
    }
    fn edit(&mut self, title: &str, text: &str) -> Result<String, Error> {
        assert_eq!(title, "Edit sample");
        assert_eq!(text, "Draft");
        Ok("Hello\r\nthere".into())
    }
}
#[test]
fn guest_edit_round_trip() {
    assert_eq!(Image::load(EDIT).unwrap().run(&mut EditHost), Ok(12));
}
#[test]
fn report_unresolved_imports() {
    let mut file = HELLO.to_vec();
    file[128 + 92 + 9] = b'X';
    let mut unknown = 0;
    yarixos_w16::imports(&file, |m, n, _, mapped| {
        assert_eq!((m, n, mapped), (&b"XSER"[..], 1, false));
        unknown += 1;
    })
    .unwrap();
    assert_eq!(unknown, 1);
}

#[test]
fn invalid_movable_callback_is_rejected() {
    let mut b = EDIT.to_vec();
    let at = b.len() - 10;
    b[at] = 2;
    assert_eq!(Image::load(&b).err(), Some(Error::Fixup));
}

#[test]
fn load_string_from_numeric_bundle() {
    let mut b = HELLO.to_vec();
    // Replace the code and fixups with LoadString(1, 1, DS:0, 4).
    let code = [
        0x6a, 1, 0x6a, 1, 0x1e, 0x6a, 0, 0x6a, 4, 0x9a, 255, 255, 0, 0, 0xcb,
    ];
    b[0xc2..0xc4].copy_from_slice(&(code.len() as u16).to_le_bytes());
    b[256..256 + code.len()].copy_from_slice(&code);
    b[271..281].copy_from_slice(&[1, 0, 3, 1, 10, 0, 2, 0, 176, 0]);
    // Append a numeric resource directory, followed by a packed string block.
    let offset = (b.len() - 128) as u16;
    b[164..166].copy_from_slice(&offset.to_le_bytes());
    b[166..168].copy_from_slice(&(offset + 24).to_le_bytes());
    for n in [0u16, 0x8006, 1, 0, 0, offset + 152, 7, 0, 0x8001, 0, 0, 0] {
        b.extend_from_slice(&n.to_le_bytes());
    }
    b.extend_from_slice(b"\0\x05Title");
    assert_eq!(Image::load(&b).unwrap().run(&mut Desktop::default()), Ok(3));
}

const PHASE3: &[u8] = include_bytes!("../../../assets/examples/w16/phase3.exe");
const DLL: &[u8] = include_bytes!("../../../assets/examples/w16/HELPER.DLL");
#[test]
fn heap_queue_and_sibling_library() {
    assert!(matches!(
        Image::load(PHASE3),
        Err(Error::Import { module: 3, .. })
    ));
    let image = Image::load_with(PHASE3, |leaf| {
        assert_eq!(leaf, "HELPER");
        Some(DLL.to_vec())
    })
    .unwrap();
    assert_eq!(image.run_diagnostic(&mut Desktop::default()), Ok(49));
}
#[test]
fn budget_and_fault_location() {
    let mut b = HELLO.to_vec();
    b[256] = 0xf4;
    assert_eq!(
        Image::load(&b)
            .unwrap()
            .run_diagnostic(&mut Desktop::default()),
        Err((15, 0, Error::Opcode(244)))
    );
    b[256] = 0xeb;
    b[257] = 0xfe;
    b[258] = 0xff;
    // Replace first instruction with a short loop, remove its relocation.
    b[0xc5] = 0;
    assert_eq!(
        Image::load(&b).unwrap().run(&mut Desktop::default()),
        Err(Error::Budget)
    );
}
#[test]
fn draw_guest() {
    struct Painter(bool);
    impl Host for Painter {
        fn message(&mut self, _: &str, _: &str) -> Result<u16, Error> {
            panic!()
        }
        fn paint(&mut self, title: &str, ops: &[yarixos_w16::Draw]) -> Result<(), Error> {
            use yarixos_w16::Draw::*;
            assert_eq!(title, "Draw sample");
            assert!(
                matches!(ops,[Rect(28,30,350,140,0,0x40b5d0),Text(54,68,s,15,0),Bitmap(36,40,4,pixels)] if s==title && pixels==&[0xff5522;12])
            );
            self.0 = true;
            Ok(())
        }
    }
    let mut host = Painter(false);
    let img = Image::load(include_bytes!("../../../assets/examples/w16/draw.exe")).unwrap();
    assert_eq!(img.run_diagnostic(&mut host), Ok(0));
    assert!(host.0);
}

#[test]
fn deferred_import_traps_with_call_site_and_registers() {
    struct Recorder(bool, bool);
    impl Host for Recorder {
        fn message(&mut self, _: &str, _: &str) -> Result<u16, Error> {
            panic!()
        }
        fn trace(&mut self, at: (u16, u16), module: &[u8], _: &[u8], ordinal: u16) {
            assert_eq!(at.0, 15);
            assert_eq!(module, b"XSER");
            assert_eq!(ordinal, 1);
            self.0 = true;
        }
        fn fault(&mut self, regs: [u16; 8], segments: [u16; 4], _: u16, bytes: &[u8]) {
            assert_ne!(regs[4], 0);
            assert_eq!(segments[0], 15);
            assert_eq!(bytes[0], 0x9a);
            self.1 = true;
        }
    }
    let mut file = HELLO.to_vec();
    file[128 + 92 + 9] = b'X';
    let mut host = Recorder(false, false);
    assert!(matches!(
        Image::probe(&file).unwrap().run(&mut host),
        Err(Error::MissingCall { ordinal: 1, .. })
    ));
    assert!(host.0 && host.1);
}
