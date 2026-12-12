//! Android ResXMLTree chunks (little endian), with UTF-8 and UTF-16 string pools.
use super::{Fields, Result};
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

const NONE: u32 = u32::MAX;
const ANDROID: &str = "http://schemas.android.com/apk/res/android";
fn word(b: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(at..at + 2)
            .ok_or("Truncated XML word")?
            .try_into()
            .unwrap(),
    ))
}
fn long(b: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(at..at + 4)
            .ok_or("Truncated XML field")?
            .try_into()
            .unwrap(),
    ))
}
fn length8(b: &[u8], pos: &mut usize) -> Result<usize> {
    let first = *b.get(*pos).ok_or("Missing string length")?;
    *pos += 1;
    if first < 128 {
        return Ok(first as usize);
    }
    let next = *b.get(*pos).ok_or("Incomplete string length")?;
    *pos += 1;
    Ok((((first & 127) as usize) << 8) | next as usize)
}
fn pool(b: &[u8], header: usize) -> Result<Vec<String>> {
    let count = long(b, 8)? as usize;
    let styles = long(b, 12)? as usize;
    let utf8 = long(b, 16)? & 0x100 != 0;
    let start = long(b, 20)? as usize;
    let stop = long(b, 24)? as usize;
    if header < 28 || count > 131072 || header + (count + styles) * 4 > start {
        return Err("Invalid XML string table".into());
    }
    let data = b
        .get(start..if stop == 0 { b.len() } else { stop })
        .ok_or("Invalid XML string pool bounds")?;
    let mut strings = Vec::with_capacity(count);
    let mut budget = 0;
    for i in 0..count {
        let mut pos = long(b, header + i * 4)? as usize;
        let s = if utf8 {
            let units = length8(data, &mut pos)?;
            let size = length8(data, &mut pos)?;
            let bytes = data.get(pos..pos + size).ok_or("Truncated UTF-8 string")?;
            let text = core::str::from_utf8(bytes).map_err(|_| "Invalid UTF-8 string")?;
            if data.get(pos + size) != Some(&0) || text.encode_utf16().count() != units {
                return Err("Malformed UTF-8 pool string".into());
            }
            text.into()
        } else {
            let first = word(data, pos)? as usize;
            pos += 2;
            let units = if first & 0x8000 == 0 {
                first
            } else {
                let next = word(data, pos)? as usize;
                pos += 2;
                ((first & 0x7fff) << 16) | next
            };
            let bytes = data
                .get(pos..pos + units * 2)
                .ok_or("Truncated UTF-16 string")?;
            if word(data, pos + units * 2)? != 0 {
                return Err("Unterminated UTF-16 pool string".into());
            }
            core::char::decode_utf16(
                bytes
                    .chunks_exact(2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]])),
            )
            .collect::<core::result::Result<String, _>>()
            .map_err(|_| "Invalid UTF-16 string")?
        };
        budget += s.len();
        if budget > 16 << 20 {
            return Err("Decoded string pool exceeds limit".into());
        }
        strings.push(s);
    }
    Ok(strings)
}
fn string(strings: &[String], id: u32) -> Result<&str> {
    strings
        .get(id as usize)
        .map(String::as_str)
        .ok_or_else(|| "Invalid manifest string index".into())
}
fn value(b: &[u8], strings: &[String]) -> Result<String> {
    if word(b, 12)? != 8 {
        return Err("Invalid typed attribute".into());
    }
    let data = long(b, 16)?;
    Ok(match b[15] {
        3 => string(strings, data)?.into(),
        0 => {
            if data == 1 {
                "@empty".into()
            } else {
                "@null".into()
            }
        }
        4 => format!("{}", f32::from_bits(data)),
        5 | 6 => {
            let radix = ((data >> 4) & 3) as usize;
            let scale = [1.0f32, 1.0 / 128.0, 1.0 / 32768.0, 1.0 / 8388608.0][radix];
            let magnitude = ((data as i32) >> 8) as f32 * scale;
            let unit = (data & 15) as usize;
            if b[15] == 5 {
                format!(
                    "{magnitude}{}",
                    ["px", "dp", "sp", "pt", "in", "mm"]
                        .get(unit)
                        .ok_or("Invalid dimension unit")?
                )
            } else {
                format!(
                    "{}{}",
                    magnitude * 100.0,
                    ["%", "%p"].get(unit).ok_or("Invalid fraction unit")?
                )
            }
        }
        0x1c..=0x1f => format!("#{data:08x}"),
        0x10 => (data as i32).to_string(),
        0x11 => format!("0x{data:x}"),
        0x12 => (data != 0).to_string(),
        1 => format!("@0x{data:08x}"),
        2 => format!("?0x{data:08x}"),
        kind => return Err(format!("Unsupported manifest value type 0x{kind:02x}")),
    })
}

pub fn decode(xml: &[u8]) -> Result<Fields> {
    if word(xml, 0)? != 3 || word(xml, 2)? != 8 || long(xml, 4)? as usize != xml.len() {
        return Err("Expected a complete compiled Android XML manifest".into());
    }
    let mut at = 8;
    let mut strings = None;
    let mut stack: Vec<(u32, u32)> = Vec::new();
    let mut fields = Fields::new();
    let mut root = false;
    let mut budget = 0;
    while at < xml.len() {
        let data = &xml[at..];
        let kind = word(data, 0)?;
        let h = word(data, 2)? as usize;
        let n = long(data, 4)? as usize;
        if h < 8 || n < h {
            return Err("Invalid XML chunk length".into());
        }
        let b = data.get(..n).ok_or("Truncated XML chunk")?;
        at += n;
        if kind == 1 {
            if strings.is_some() || root {
                return Err("Unexpected second XML string pool".into());
            }
            strings = Some(pool(b, h)?);
            continue;
        }
        let strings = strings.as_deref().ok_or("Missing XML string pool")?;
        match kind {
            0x180 => {} // resource ID map
            0x100 | 0x101 => {
                if h < 16 {
                    return Err("Invalid namespace header".into());
                }
                string(strings, long(b, h + 4)?)?;
            }
            0x102 => {
                if h < 16 || stack.len() >= 128 {
                    return Err("Invalid XML node header or depth".into());
                }
                let ns = long(b, h)?;
                let id = long(b, h + 4)?;
                let tag = string(strings, id)?;
                let start = word(b, h + 8)? as usize;
                let stride = word(b, h + 10)? as usize;
                let count = word(b, h + 12)? as usize;
                if start < 20 || stride < 20 || h + start + stride * count > b.len() {
                    return Err("Invalid XML attribute table".into());
                }
                let parent = stack
                    .last()
                    .map(|&(_, id)| string(strings, id))
                    .transpose()?;
                if parent.is_none() {
                    if root || tag != "manifest" || ns != NONE {
                        return Err("Invalid manifest root".into());
                    }
                    root = true;
                }
                let component = stack.len() == 2
                    && parent == Some("application")
                    && matches!(
                        tag,
                        "activity" | "activity-alias" | "service" | "receiver" | "provider"
                    );
                let permission =
                    stack.len() == 1 && matches!(tag, "uses-permission" | "uses-permission-sdk-23");
                let mut attrs = Fields::new();
                for a in b[h + start..h + start + stride * count].chunks_exact(stride) {
                    let attr = string(strings, long(a, 4)?)?;
                    let namespace = long(a, 0)?;
                    let android = namespace != NONE && string(strings, namespace)? == ANDROID;
                    let wanted = ns == NONE
                        && match tag {
                            "manifest" if stack.is_empty() => {
                                (attr == "package" && namespace == NONE)
                                    || (android
                                        && matches!(
                                            attr,
                                            "versionCode" | "versionCodeMajor" | "versionName"
                                        ))
                            }
                            "uses-sdk" if stack.len() == 1 => {
                                android && matches!(attr, "minSdkVersion" | "targetSdkVersion")
                            }
                            "application" if stack.len() == 1 => {
                                android
                                    && matches!(
                                        attr,
                                        "debuggable"
                                            | "allowBackup"
                                            | "usesCleartextTraffic"
                                            | "networkSecurityConfig"
                                            | "testOnly"
                                            | "fullBackupContent"
                                            | "dataExtractionRules"
                                    )
                            }
                            _ if component => {
                                android
                                    && matches!(
                                        attr,
                                        "name"
                                            | "exported"
                                            | "enabled"
                                            | "permission"
                                            | "targetActivity"
                                            | "authorities"
                                    )
                            }
                            _ if permission => {
                                android
                                    && matches!(
                                        attr,
                                        "name" | "maxSdkVersion" | "usesPermissionFlags"
                                    )
                            }
                            _ => false,
                        };
                    if wanted {
                        let v = value(a, strings)?;
                        budget += v.len() + attr.len() + 64;
                        if budget > 4 << 20 {
                            return Err("Manifest report exceeds limit".into());
                        }
                        if attrs.insert(attr.into(), v).is_some() {
                            return Err("Duplicate manifest attribute".into());
                        }
                    }
                }
                if ns == NONE && (component || permission) {
                    let name = attrs
                        .remove("name")
                        .ok_or("Missing component or permission name")?;
                    let key = format!("{tag} {name}");
                    if component {
                        attrs
                            .entry("exported".into())
                            .or_insert_with(|| "omitted".into());
                    }
                    // Keep declared attributes together under the stable component or permission name.
                    let attributes =
                        yarixos_json::Value::Object(attrs.into_iter().collect()).to_string();
                    if fields.insert(key, attributes).is_some() {
                        return Err(format!("Repeated {tag} declaration for {name}"));
                    }
                } else {
                    for (key, v) in attrs {
                        let key = if tag == "application" {
                            format!("application.{key}")
                        } else {
                            key
                        };
                        if fields.insert(key, v).is_some() {
                            return Err("Repeated manifest field".into());
                        }
                    }
                }
                stack.push((ns, id));
            }
            0x103 => {
                if h < 16 || stack.pop() != Some((long(b, h)?, long(b, h + 4)?)) {
                    return Err("Mismatched XML end element".into());
                }
            }
            0x104 => {
                if stack.is_empty() {
                    return Err("Text outside XML root".into());
                }
            }
            _ => return Err(format!("Unsupported XML chunk 0x{kind:04x}")),
        }
    }
    if !stack.is_empty() || !fields.contains_key("package") {
        return Err("Incomplete Android manifest".into());
    }
    Ok(fields)
}

/// Render Android binary XML for a readable workspace sidecar.
pub fn render_xml(xml: &[u8]) -> Result<String> {
    if word(xml, 0)? != 3 || word(xml, 2)? != 8 || long(xml, 4)? as usize != xml.len() {
        return Err("Expected compiled Android XML".into());
    }
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    let mut strings = Vec::new();
    let mut namespaces = Vec::<(u32, u32)>::new();
    let mut pending = 0;
    let mut elements = Vec::new();
    let mut at = 8;
    while at < xml.len() {
        let data = &xml[at..];
        let kind = word(data, 0)?;
        let h = word(data, 2)? as usize;
        let n = long(data, 4)? as usize;
        if h < 8 || n < h {
            return Err("Invalid XML chunk".into());
        }
        let b = data.get(..n).ok_or("Truncated XML")?;
        at += n;
        let qualified = |ns, name| -> Result<String> {
            let name = string(&strings, name)?;
            if ns != NONE {
                let &(prefix, _) = namespaces
                    .iter()
                    .rev()
                    .find(|(_, uri)| *uri == ns)
                    .ok_or("Missing namespace")?;
                if prefix != NONE {
                    let prefix = string(&strings, prefix)?;
                    if !prefix.is_empty() {
                        return Ok(format!("{prefix}:{name}"));
                    }
                }
            }
            Ok(name.into())
        };
        match kind {
            1 => strings = pool(b, h)?,
            0x180 => (),
            0x100 => {
                namespaces.push((long(b, h)?, long(b, h + 4)?));
                pending += 1;
            }
            0x101 => {
                if namespaces.pop() != Some((long(b, h)?, long(b, h + 4)?)) || pending != 0 {
                    return Err("Invalid namespace scope".into());
                }
            }
            0x102 => {
                if elements.len() >= 128 {
                    return Err("XML depth exceeds limit".into());
                }
                let tag = qualified(long(b, h)?, long(b, h + 4)?)?;
                out.push_str(&format!("{}<{tag}", "  ".repeat(elements.len())));
                for &(prefix, uri) in &namespaces[namespaces.len() - pending..] {
                    out.push_str(" xmlns");
                    if prefix != NONE && !string(&strings, prefix)?.is_empty() {
                        out.push(':');
                        out.push_str(string(&strings, prefix)?);
                    }
                    attr(&mut out, string(&strings, uri)?);
                }
                pending = 0;
                let start = word(b, h + 8)? as usize;
                let stride = word(b, h + 10)? as usize;
                let count = word(b, h + 12)? as usize;
                if start < 20 || stride < 20 {
                    return Err("Invalid XML attributes".into());
                }
                let attrs = b
                    .get(h + start..h + start + stride * count)
                    .ok_or("Truncated attributes")?;
                for a in attrs.chunks_exact(stride) {
                    out.push(' ');
                    out.push_str(&qualified(long(a, 0)?, long(a, 4)?)?);
                    let raw = long(a, 8)?;
                    if raw != NONE {
                        attr(&mut out, string(&strings, raw)?);
                    } else {
                        attr(&mut out, &value(a, &strings)?);
                    }
                }
                out.push_str(">\n");
                elements.push(tag);
            }
            0x103 => {
                let tag = qualified(long(b, h)?, long(b, h + 4)?)?;
                if elements.pop().as_ref() != Some(&tag) {
                    return Err("Invalid closing element".into());
                }
                out.push_str(&format!("{}</{tag}>\n", "  ".repeat(elements.len())));
            }
            0x104 => {
                escape(&mut out, string(&strings, long(b, h)?)?);
            }
            _ => return Err(format!("Unsupported XML chunk {kind:#x}")),
        }
        if out.len() > 16 << 20 {
            return Err("Decoded XML exceeds limit".into());
        }
    }
    if !elements.is_empty() || !namespaces.is_empty() {
        return Err("Incomplete XML".into());
    }
    Ok(out)
}
fn escape(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}
fn attr(out: &mut String, s: &str) {
    out.push_str("=\"");
    escape(out, s);
    out.push('"');
}
