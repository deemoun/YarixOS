//! Exact matches against manifest declarations and DEX method IDs.
use super::*;
use yarixos_json::Value;

pub const DEFAULT_RULES: &str = include_str!("../../../assets/etc/apk-rules.json");

pub struct Rules(Vec<Rule>);
struct Rule {
    id: String,
    category: String,
    description: String,
    dex: bool,
    key: String,
    value: String,
}
impl Rules {
    pub fn parse(text: &str) -> Result<Self> {
        if text.len() > 256 * 1024 {
            return Err("Rule file exceeds 256 KiB".into());
        }
        let root = yarixos_json::parse_str(text).map_err(|e| format!("Invalid rule JSON: {e:?}"))?;
        if root.get("version").and_then(Value::as_u64) != Some(1) {
            return Err("Expected rule format version 1".into());
        }
        let rows = root
            .get("rules")
            .and_then(Value::as_array)
            .ok_or("Expected rules array")?;
        if rows.len() > 256 {
            return Err("Maximum 256 rules".into());
        }
        let mut rules = Vec::<Rule>::new();
        for (i, row) in rows.iter().enumerate() {
            let object = row
                .as_object()
                .ok_or_else(|| format!("Rule {} must be an object", i + 1))?;
            for (key, _) in object.iter() {
                if !matches!(
                    key,
                    "id" | "description" | "category" | "match_type" | "key" | "value"
                ) {
                    return Err(format!("Rule {}: unsupported field {key}", i + 1));
                }
            }
            let field = |k| {
                row.get(k)
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
                    .map(String::from)
                    .ok_or_else(|| format!("Rule {}: invalid {k}", i + 1))
            };
            let id = field("id")?;
            if rules.iter().any(|r| r.id == id) {
                return Err(format!("Duplicate rule {id}"));
            }
            let dex = match field("match_type")?.as_str() {
                "dex_method" => true,
                "manifest" => false,
                other => return Err(format!("Rule {id}: unknown match_type {other}")),
            };
            rules.push(Rule {
                id,
                category: field("category")?,
                description: field("description")?,
                dex,
                key: field("key")?,
                value: field("value")?,
            });
        }
        Ok(Self(rules))
    }
    pub(super) fn manifest(&self, fields: &Fields, hits: &mut Vec<Value>) {
        for r in &self.0 {
            if !r.dex && fields.get(&r.key) == Some(&r.value) {
                hits.push(r.hit("AndroidManifest.xml", format!("{}={}", r.key, r.value)));
            }
        }
    }
    pub(super) fn call(
        &self,
        path: &str,
        class: &str,
        method: &str,
        caller: &str,
        offset: usize,
        line: usize,
        hits: &mut Vec<Value>,
    ) -> Result<()> {
        for r in &self.0 {
            if r.dex && r.key == class && r.value == method {
                if hits.len() >= 8192 {
                    return Err("Instruction findings exceed 8192 limit".into());
                }
                let mut hit = r.hit(path, format!("{class}->{method}"));
                let obj = hit.as_object_mut().unwrap();
                obj.insert("caller", caller);
                obj.insert("codeUnitOffset", offset as u64);
                obj.insert("listingLine", line as u64 + 1);
                hits.push(hit);
            }
        }
        Ok(())
    }
    pub(super) fn dex(&self, path: &str, b: &[u8], hits: &mut Vec<Value>) -> Result<()> {
        let err = || format!("Invalid or unsupported DEX method table in {path}");
        let u32at = |i: usize| {
            b.get(i..i + 4)
                .map(|s| u32::from_le_bytes(s.try_into().unwrap()) as usize)
        };
        if b.get(..4) != Some(b"dex\n")
            || !matches!(
                b.get(4..8),
                Some(b"035\0" | b"037\0" | b"038\0" | b"039\0" | b"040\0")
            )
            || u32at(32) != Some(b.len())
            || u32at(40) != Some(0x12345678)
        {
            return Err(err());
        }
        let table = |at, stride| -> Result<&[u8]> {
            let count = u32at(at).ok_or_else(err)?;
            let start = u32at(at + 4).ok_or_else(err)?;
            b.get(start..start + count * stride).ok_or_else(err)
        };
        let strings = table(56, 4)?;
        let types = table(64, 4)?;
        let methods = table(88, 8)?;
        let word = |table: &[u8], idx: usize| {
            table
                .get(idx * 4..idx * 4 + 4)
                .map(|v| u32::from_le_bytes(v.try_into().unwrap()) as usize)
                .ok_or_else(err)
        };
        let string = |idx| -> Result<&[u8]> {
            let start = word(strings, idx)?;
            let tail = b.get(start..).ok_or_else(err)?;
            let prefix = tail
                .iter()
                .take(5)
                .position(|c| c & 128 == 0)
                .ok_or_else(err)?
                + 1;
            let data = &tail[prefix..];
            // Rule operands are bounded to 512 bytes. Longer identifiers cannot match.
            match data.iter().take(513).position(|c| *c == 0) {
                Some(end) => Ok(&data[..end]),
                None if data.len() >= 513 => Ok(&data[..513]),
                None => Err(err()),
            }
        };
        let mut offsets = vec![None; self.0.len()];
        let methods_start = u32at(92).ok_or_else(err)?;
        for (slot, m) in methods.chunks_exact(8).enumerate() {
            let class = string(word(types, u16::from_le_bytes([m[0], m[1]]) as usize)?)?;
            let name = string(u32::from_le_bytes(m[4..8].try_into().unwrap()) as usize)?;
            for (index, r) in self.0.iter().enumerate() {
                if r.dex
                    && offsets[index].is_none()
                    && r.key.as_bytes() == class
                    && r.value.as_bytes() == name
                {
                    offsets[index] = Some(methods_start + slot * 8);
                }
            }
        }
        for (rule, offset) in self.0.iter().zip(offsets) {
            if let Some(offset) = offset {
                let mut hit = rule.hit(path, format!("{}->{}", rule.key, rule.value));
                hit.as_object_mut()
                    .unwrap()
                    .insert("methodIdOffset", offset as u64);
                hits.push(hit);
            }
        }
        Ok(())
    }
}
impl Rule {
    fn hit(&self, path: &str, evidence: String) -> Value {
        Value::object([
            ("id", self.id.as_str().into()),
            ("category", self.category.as_str().into()),
            ("description", self.description.as_str().into()),
            ("source", path.into()),
            ("attribute", self.key.as_str().into()),
            ("evidence", evidence.into()),
        ])
    }
}
