use yarixos_w16::{Error, Frame, Host, Image, Input, package::*};

#[test]
fn destination_is_a_single_directory() {
    let inf =
        b"[Destination]\nDir=c:\\demo\n[Install]\n1=demo.bin,z\n[Group]\n1=demo.exe\",\"Example";
    let p = Plan::parse(inf).unwrap();
    assert_eq!(p.folder, "DEMO");
    assert_eq!(p.program, "DEMO.EXE");
    for bad in ["..", "bad/dir", "C:OTHER", ".hidden", "\\server"] {
        assert!(Plan::parse(String::from_utf8_lossy(inf).replace("demo", bad).as_bytes()).is_none())
    }
}
#[test]
fn bounded_settings_round_trip() {
    let mut settings = Settings::default();
    settings
        .ini
        .insert("TEST\\WIN.INI".into(), b"[section]\r\nflag=1".to_vec());
    settings.registry.insert(".TXT".into(), "textfile".into());
    let bytes = settings.encode().unwrap();
    assert_eq!(Settings::decode(&bytes), Some(settings));
    assert!(Settings::decode(&bytes[..bytes.len() - 1]).is_none());
    assert!(Settings::decode(b"W16S1\x01\x08\x00\x00../X.INI").is_none());
}

#[derive(Default)]
struct Guest {
    resources: Vec<(String, Vec<u8>)>,
    frame: bool,
    closed: bool,
    saved: bool,
}
impl Host for Guest {
    fn package_files(&mut self) -> Vec<(String, Vec<u8>)> {
        (0..12)
            .map(|i| (format!("TEST{i}.TXT"), vec![1, 2]))
            .chain(self.resources.iter().cloned())
            .collect()
    }
    fn image_name(&self) -> &str {
        "TCMD16.EXE"
    }
    fn settings(&mut self) -> Option<(String, Settings)> {
        let mut settings = Settings::default();
        settings.ini.insert(
            "TOTALCMD\\WINCMD.INI".into(),
            b"[CONFIGURATION]\r\nINSTALLDIR=C:\\TOTALCMD\r\nFirstTime=0\r\n[left]\r\npath=C:\\TOTALCMD\\\r\n[right]\r\npath=C:\\\r\n".to_vec(),
        );
        Some(("TOTALCMD".into(), settings))
    }
    fn save_settings(&mut self, s: Settings) {
        assert!(s.encode().is_some());
        self.saved = true;
    }
    fn message(&mut self, title: &str, text: &str) -> Result<u16, Error> {
        panic!("{title} {text}")
    }
    fn input(&mut self, f: Frame<'_>, deadline: Option<u64>) -> Result<Input, Error> {
        assert!(f.title.contains("Total Commander"));
        if deadline.is_none() && !self.closed {
            // The guest positions each caption with a separate viewport.
            // A label recorded outside its effective clip is invisible.
            use yarixos_w16::Draw;
            // The real owner-draw callback copies a color strip from the
            // memory DC. Blank button frames alone must not pass.
            assert!(
                f.drawing.iter().any(|op| matches!(op,
                    Draw::Bitmap(_,y,w,pixels) if *y<30 && *w>=320 &&
                    pixels.iter().filter(|&&p| (p>>16)&255 != p&255).count()>50
                )),
                "no colored toolbar bitmap"
            );
            let mut clip = None;
            let mut visible = Vec::new();
            for op in f.drawing {
                match op {
                    Draw::Clip(area) => clip = *area,
                    Draw::Text(x, y, s, ..)
                    | Draw::FixedText(x, y, s, ..)
                    | Draw::StyledText(x, y, s, ..)
                        if clip.is_none_or(|[l, t, r, b]| {
                            (l..r).contains(x) && (t..b).contains(y)
                        }) =>
                    {
                        visible.push(s.as_str())
                    }
                    _ => {}
                }
            }
            for label in ["F3 View", "F5 Copy", "F8 Delete", "Alt+F4 Exit"] {
                assert!(visible.contains(&label), "{label}");
            }
            // Only the guest knows which item belongs to each drive view.
            for label in ["test0", "test10", "[totalcmd]"] {
                assert!(f.drawing.iter().any(|o|matches!(o,Draw::Text(_,_,s,..)|Draw::StyledText(_,_,s,..)|Draw::FixedText(_,_,s,..) if s.eq_ignore_ascii_case(label))),"{label}");
            }
        }
        self.frame = true;
        if !self.closed && deadline.is_none() {
            self.closed = true;
            return Ok(Input {
                event: Some([16, 0, 0, 0]),
                edit: None,
            });
        }
        Ok(Input::default())
    }
}

#[test]
#[ignore = "requires local Total Commander 6.58 installation media"]
fn install_and_run() {
    let dir = std::path::Path::new("../../Shared/tc16v658");
    let plan = Plan::parse(&std::fs::read(dir.join("INSTALL.INF")).unwrap()).unwrap();
    let mut budget = 12 * 1024 * 1024;
    let mut host = Guest::default();
    let mut exe = Vec::new();
    let mut manual = false;
    let mut count = 0;
    for name in &plan.archives {
        let archive = std::fs::read(dir.join(name)).unwrap();
        count += unpack(&archive, &mut budget, |p, v| {
            if p == "TOTALCMD.HLP" {
                let text = yarixos_w16::help::text(v).unwrap();
                assert!(text.contains("Total Commander") && text.len() > 100000);
                assert!(yarixos_w16::help::text(&v[..v.len() / 2]).is_none());
                manual = true;
            }
            if matches!(p, "DEFAULT.BAR" | "WCMICONS.DLL") {
                host.resources.push((p.into(), v.to_vec()));
            }
            if p == plan.program {
                exe = v.to_vec()
            }
            true
        })
        .unwrap();
        assert!(unpack(&archive, &mut 1, |_, _| true).is_none());
    }
    assert_eq!(count, 51);
    assert!(manual);
    let icon = yarixos_w16::icon::application_icon(&exe).unwrap();
    assert!(icon.iter().any(|&p| p == 0));
    assert!(icon.iter().any(|&p| p >> 24 == 255));
    assert_eq!(host.resources.len(), 2);
    assert_eq!(Image::probe(&exe).unwrap().run_diagnostic(&mut host), Ok(0));
    assert!(host.frame && host.closed && host.saved);
}
