use yarix_apk::{Package, diff_report, inspect, inspect_report};

const OLD: &[u8] = include_bytes!("fixtures/qa-1.apk");
const NEW: &[u8] = include_bytes!("fixtures/qa-2.apk");
const REPACK: &[u8] = include_bytes!("fixtures/qa-1-repacked.apk");
fn read(b: &[u8]) -> yarix_apk::Result<Package> {
    inspect(b.len() as u64, |at, buf| {
        buf.copy_from_slice(
            b.get(at as usize..at as usize + buf.len())
                .ok_or("out of range")?,
        );
        Ok(())
    })
}
#[test]
fn compares_compiled_android_builds() {
    let a = read(OLD).unwrap();
    let b = read(NEW).unwrap();
    assert_eq!(a.manifest["package"], "dev.yarix.qa");
    assert_eq!(a.manifest["minSdkVersion"], "23");
    assert_eq!(a.manifest["targetSdkVersion"], "28");
    let info = inspect_report("old", &a).json;
    assert_eq!(
        info.get("manifest")
            .unwrap()
            .get("activity .Main")
            .unwrap()
            .get("exported")
            .unwrap()
            .as_str(),
        Some("omitted")
    );
    let r = diff_report("old", &a, "new", &b);
    let changes = r.json.get("changes").unwrap().as_array().unwrap();
    let keys: Vec<_> = changes
        .iter()
        .map(|c| c.get("key").unwrap().as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            "activity .Main",
            "uses-permission android.permission.INTERNET",
            "versionCode",
            "versionName",
            "lib/arm64-v8a/libsample.so",
            "AndroidManifest.xml"
        ]
    );
    assert_eq!(
        changes[0]
            .get("new")
            .unwrap()
            .get("exported")
            .unwrap()
            .as_str(),
        Some("true")
    );
    assert!(a.entries.contains_key("classes.dex"));
    let reverse = diff_report("new", &b, "old", &a);
    assert_eq!(
        reverse.json.get("changes").unwrap().as_array().unwrap()[1]
            .get("change")
            .unwrap()
            .as_str(),
        Some("removed")
    );
}
#[test]
fn repack_changes_only_archive_identity() {
    let a = read(OLD).unwrap();
    let b = read(REPACK).unwrap();
    assert_ne!(a.sha256, b.sha256);
    assert!(
        diff_report("a", &a, "b", &b)
            .json
            .get("changes")
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty()
    );
}
#[test]
fn truncated_or_corrupt_entries_fail() {
    assert!(read(&OLD[..OLD.len() - 1]).is_err());
    let mut corrupt = REPACK.to_vec();
    let i = corrupt.windows(4).position(|b| b == b"\x7fELF").unwrap();
    corrupt[i] ^= 1;
    assert!(read(&corrupt).is_err());
}

#[test]
fn custom_dex_rules_match_owner_and_method_together() {
    let text = r#"{"version":1,"rules":[
        {"id":"found","category":"qa","description":"Constructor reference","match_type":"dex_method","key":"Landroid/app/Activity;","value":"<init>"},
        {"id":"wrong-owner","category":"qa","description":"Different owner","match_type":"dex_method","key":"Lother/Activity;","value":"<init>"}
    ]}"#;
    let rules = yarix_apk::Rules::parse(text).unwrap();
    let p = yarix_apk::inspect_with_rules(
        OLD.len() as u64,
        |at, buf| {
            buf.copy_from_slice(&OLD[at as usize..at as usize + buf.len()]);
            Ok(())
        },
        &rules,
    )
    .unwrap();
    assert!(p.scan_notes.is_empty());
    assert_eq!(p.findings.len(), 1);
    let f = &p.findings[0];
    let row = f.get("listingLine").unwrap().as_u64().unwrap() as usize - 1;
    assert_eq!(
        p.smali.lines[row],
        "    invoke-direct {v0}, Landroid/app/Activity;-><init>()V"
    );
    assert_eq!(
        f.get("caller").unwrap().as_str(),
        Some("Ldev/yarix/qa/Main;-><init>()V")
    );
    let (dex, _) = p
        .entry_prefix("classes.dex", usize::MAX, |at, buf| {
            buf.copy_from_slice(&OLD[at as usize..at as usize + buf.len()]);
            Ok(())
        })
        .unwrap();
    let evidence = f.get("evidence").unwrap().as_str().unwrap();
    let site = yarix_apk::find_call_site("classes.dex", &dex, evidence, None, None)
        .unwrap()
        .unwrap();
    assert_eq!(site.lines[site.line], p.smali.lines[row]);
    assert_eq!(
        Some(site.caller.as_str()),
        f.get("caller").unwrap().as_str()
    );
    assert!(
        yarix_apk::find_call_site("classes.dex", &dex, evidence, Some(&site.caller), Some(1))
            .unwrap()
            .is_none()
    );
    assert_eq!(f.get("codeUnitOffset").unwrap().as_u64(), Some(0));
    assert_eq!(p.findings[0].get("id").unwrap().as_str(), Some("found"));
    assert_eq!(
        p.findings[0].get("source").unwrap().as_str(),
        Some("classes.dex")
    );
    assert!(yarix_apk::Rules::parse(&text.replace("wrong-owner", "found")).is_err());
    assert!(yarix_apk::Rules::parse(&text.replace("dex_method", "typo")).is_err());
}

#[test]
fn switch_and_exception_targets_are_emitted_in_smali() {
    let p = read(include_bytes!("fixtures/flow.apk")).unwrap();
    assert!(p.scan_notes.is_empty(), "{:?}", p.scan_notes);
    let text = p.smali.lines.join("\n");
    for expected in [
        ".packed-switch 1",
        ".end packed-switch",
        ".catch Ljava/lang/NullPointerException;",
        "Ljava/lang/String;->length()I",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    for token in text
        .split(|c: char| c.is_whitespace() || c == ',' || c == '}' || c == '{')
        .filter(|s| s.starts_with(":L"))
    {
        assert!(p.smali.lines.iter().any(|l| l.trim() == token), "{token}");
    }
}

#[test]
fn previews_selected_entry_bytes_in_stored_and_recompressed_apks() {
    for apk in [OLD, REPACK] {
        let package = read(apk).unwrap();
        let (bytes, size) = package
            .entry_prefix("classes.dex", 4, |at, buf| {
                buf.copy_from_slice(&apk[at as usize..at as usize + buf.len()]);
                Ok(())
            })
            .unwrap();
        assert_eq!(bytes, b"dex\n");
        assert!(size > 4);
    }
}

#[test]
fn workspace_exports_readable_manifest_and_exact_entry_bytes() {
    for apk in [OLD, REPACK] {
        let p = read(apk).unwrap();
        let mut content = Vec::new();
        let size = p
            .stream_entry(
                "AndroidManifest.xml",
                u64::MAX,
                |at, buf| {
                    buf.copy_from_slice(&apk[at as usize..at as usize + buf.len()]);
                    Ok(())
                },
                |chunk| {
                    content.extend_from_slice(chunk);
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(size as usize, content.len());
        let xml = yarix_apk::render_xml(&content).unwrap();
        assert!(xml.contains("<manifest"));
        assert!(xml.contains("package=\"dev.yarix.qa\""));
        assert!(xml.contains("xmlns:android=\"http://schemas.android.com/apk/res/android\""));
        assert!(xml.ends_with("</manifest>\n"));
        assert!(yarix_apk::render_xml(&content[..content.len() - 1]).is_err());
    }
}

#[test]
fn repack_preserves_entries_and_signs_only_on_request() {
    use yarix_apk::pack::{Identity, Writer};
    let source = |at: u64, buf: &mut [u8]| {
        buf.copy_from_slice(&OLD[at as usize..at as usize + buf.len()]);
        Ok(())
    };
    let baseline = read(OLD).unwrap();
    let identity = Identity::debug(&[1; 32]).unwrap();
    for signer in [None, Some(&identity)] {
        let mut writer = Writer::default();
        assert!(writer.directory("../outside").is_err());
        for name in baseline.entries.keys() {
            let (bytes, _) = baseline
                .entry_prefix(name, OLD.len() * 100, source)
                .unwrap();
            writer.file(name, &bytes, &baseline, source).unwrap();
        }
        writer
            .file("res/raw/new.txt", b"new asset", &baseline, source)
            .unwrap();
        let packed = writer.finish(signer).unwrap();
        let reopened = read(&packed).unwrap();
        assert!(reopened.entries.contains_key("res/raw/new.txt"));
        assert_eq!(
            reopened.entries["AndroidManifest.xml"],
            baseline.entries["AndroidManifest.xml"]
        );
        assert_eq!(
            packed.windows(16).any(|w| w == b"APK Sig Block 42"),
            signer.is_some()
        );
        assert_eq!(
            reopened.entries.contains_key("META-INF/MANIFEST.MF"),
            signer.is_some()
        );
    }
}

#[test]
fn packs_only_the_supplied_tree_without_a_snapshot() {
    let source = |at: u64, buf: &mut [u8]| {
        buf.copy_from_slice(&OLD[at as usize..at as usize + buf.len()]);
        Ok(())
    };
    let original = read(OLD).unwrap();
    let (manifest, _) = original
        .entry_prefix("AndroidManifest.xml", OLD.len(), source)
        .unwrap();
    let mut zip = yarix_apk::pack::Writer::default();
    zip.workspace_file("AndroidManifest.xml", &manifest)
        .unwrap();
    zip.workspace_file("res/raw/notes.txt", b"new text")
        .unwrap();
    zip.workspace_file("META-INF/OLD.RSA", b"obsolete signature")
        .unwrap();
    let apk = zip.finish(None).unwrap();
    let packed = read(&apk).unwrap();
    assert_eq!(packed.entries.len(), 2);
    assert!(packed.entries.contains_key("res/raw/notes.txt"));
    assert_eq!(
        packed.entries["AndroidManifest.xml"],
        original.entries["AndroidManifest.xml"]
    );
}
