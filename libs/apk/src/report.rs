use super::{Fields, Package};
use alloc::{
    collections::BTreeSet,
    format,
    string::{String, ToString},
    vec::Vec,
};
use yarixos_json::Value;

pub struct Report {
    pub lines: Vec<String>,
    pub json: Value,
}
fn category(path: &str) -> &'static str {
    if !path.contains('/') && path.ends_with(".dex") {
        "DEX"
    } else if path.starts_with("lib/") && path.ends_with(".so") {
        "Native libraries"
    } else {
        "Other entries"
    }
}
fn display(s: &str) -> String {
    let mut text = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_control() {
            text.extend(c.escape_default())
        } else {
            text.push(c)
        }
    }
    text
}
fn identity(path: &str, p: &Package) -> Value {
    Value::object([
        ("path", path.into()),
        ("package", p.manifest["package"].as_str().into()),
        (
            "versionName",
            p.manifest
                .get("versionName")
                .cloned()
                .map(Value::from)
                .unwrap_or(Value::Null),
        ),
        (
            "versionCode",
            p.manifest
                .get("versionCode")
                .cloned()
                .map(Value::from)
                .unwrap_or(Value::Null),
        ),
        ("sha256", p.sha256.as_str().into()),
    ])
}
fn heading(path: &str, p: &Package) -> String {
    format!(
        "{}   {}   version {} ({})",
        display(path),
        display(&p.manifest["package"]),
        display(
            p.manifest
                .get("versionName")
                .map_or("omitted", String::as_str)
        ),
        display(
            p.manifest
                .get("versionCode")
                .map_or("omitted", String::as_str)
        )
    )
}
fn manifest_value(key: &str, v: &str) -> Value {
    if key.contains(' ') {
        yarixos_json::parse_str(v).expect("serialized attributes")
    } else {
        v.into()
    }
}
pub fn scan_report(path: &str, p: &Package) -> Report {
    let mut lines = alloc::vec![
        heading(path, p),
        format!("Rule matches: {}", p.findings.len())
    ];
    for (i, f) in p.findings.iter().enumerate() {
        let field = |k| f.get(k).and_then(Value::as_str).unwrap_or("");
        lines.push(format!(
            "{}. [{}] {} — {}",
            i + 1,
            field("id"),
            field("category"),
            field("description")
        ));
        lines.push(format!(
            "  {}  {}",
            display(field("source")),
            format!(
                "{}{}",
                display(field("evidence")),
                f.get("codeUnitOffset")
                    .and_then(Value::as_u64)
                    .map(|o| format!(" in {} +0x{o:x}", display(field("caller"))))
                    .unwrap_or_default()
            )
        ));
    }
    for note in &p.scan_notes {
        lines.push(format!("Incomplete scan: {}", display(note)));
    }
    let notes: Vec<Value> = p.scan_notes.iter().cloned().map(Value::from).collect();
    Report {
        lines,
        json: Value::object([
            ("apk", identity(path, p)),
            ("findings", p.findings.clone().into()),
            ("scanNotes", notes.into()),
        ]),
    }
}
pub fn inspect_report(path: &str, p: &Package) -> Report {
    let Report {
        mut lines,
        mut json,
    } = scan_report(path, p);
    lines.push(format!("SHA-256  {}", p.sha256));
    lines.push("Manifest".into());
    let manifest = Value::Object(
        p.manifest
            .iter()
            .map(|(k, v)| {
                lines.push(format!("{}  {}", display(k), display(v)));
                (k.clone(), manifest_value(k, v))
            })
            .collect(),
    );
    let mut entries = Vec::new();
    for group in ["DEX", "Native libraries", "Other entries"] {
        lines.push(group.into());
        for (k, v) in p.entries.iter().filter(|(k, _)| category(k) == group) {
            lines.push(display(k));
            entries.push(Value::object([
                ("path", k.as_str().into()),
                ("category", group.into()),
                ("sha256", v.as_str().into()),
            ]));
        }
    }
    let obj = json.as_object_mut().unwrap();
    obj.insert("manifest", manifest);
    obj.insert("entries", entries);
    Report { lines, json }
}
pub fn diff_report(old: &str, a: &Package, new: &str, b: &Package) -> Report {
    let mut lines = alloc::vec![
        format!("Old  {}", heading(old, a)),
        format!("New  {}", heading(new, b)),
        format!("Old SHA-256  {}", a.sha256),
        format!("New SHA-256  {}", b.sha256)
    ];
    let mut changes = Vec::new();
    for group in ["Manifest", "DEX", "Native libraries", "Other entries"] {
        let (first, second): (&Fields, &Fields) = if group == "Manifest" {
            (&a.manifest, &b.manifest)
        } else {
            (&a.entries, &b.entries)
        };
        let keys: BTreeSet<_> = first
            .keys()
            .chain(second.keys())
            .filter(|k| group == "Manifest" || category(k) == group)
            .collect();
        let mut started = false;
        for k in keys {
            let before = first.get(k);
            let after = second.get(k);
            if before == after {
                continue;
            }
            if !started {
                lines.push(group.into());
                started = true
            }
            let action = if before.is_none() {
                "added"
            } else if after.is_none() {
                "removed"
            } else {
                "changed"
            };
            lines.push(format!("{action}  {}", display(k)));
            for (label, v) in [("old", before), ("new", after)] {
                if let Some(v) = v {
                    lines.push(format!("    {label}  {}", display(v)))
                }
            }
            let val = |v: Option<&String>| {
                v.map(|v| {
                    if group == "Manifest" {
                        manifest_value(k, v)
                    } else {
                        v.as_str().into()
                    }
                })
                .unwrap_or(Value::Null)
            };
            changes.push(Value::object([
                ("category", group.into()),
                ("key", k.as_str().into()),
                ("change", action.into()),
                ("old", val(before)),
                ("new", val(after)),
            ]));
        }
    }
    if changes.is_empty() {
        lines.push("No entry content changes.".to_string())
    }
    Report {
        lines,
        json: Value::object([
            ("old", identity(old, a)),
            ("new", identity(new, b)),
            ("changes", changes.into()),
        ]),
    }
}
