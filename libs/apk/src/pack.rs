//! APK ZIP32 writer and Android v1/v2 signing. File I/O stays with the caller.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use p256::{
    ecdsa::{
        Signature, SigningKey,
        signature::{Signer, Verifier},
    },
    pkcs8::{DecodePrivateKey, EncodePublicKey},
};
use rsa::{Pkcs1v15Sign, RsaPrivateKey, RsaPublicKey};

pub mod store;
enum Key {
    Ec(SigningKey),
    Rsa(RsaPrivateKey),
}
pub struct Identity {
    key: Key,
    cert: Vec<u8>,
    public: Vec<u8>,
}

pub(super) fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    if body.len() < 128 {
        out.push(body.len() as u8)
    } else {
        let len = body.len().to_be_bytes();
        let first = len.iter().position(|&v| v != 0).unwrap();
        out.push(0x80 | (len.len() - first) as u8);
        out.extend_from_slice(&len[first..]);
    }
    out.extend_from_slice(body);
    out
}
fn seq(parts: &[&[u8]]) -> Vec<u8> {
    tlv(0x30, &parts.concat())
}
fn oid(bytes: &[u8]) -> Vec<u8> {
    tlv(6, bytes)
}
const EC_SHA256: &[u8] = b"\x2a\x86\x48\xce\x3d\x04\x03\x02";
const SHA256_OID: &[u8] = b"\x60\x86\x48\x01\x65\x03\x04\x02\x01";
const RSA_OID: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x01\x01";
impl Key {
    fn public(&self) -> Result<Vec<u8>> {
        let der = match self {
            Self::Ec(k) => k.verifying_key().to_public_key_der(),
            Self::Rsa(k) => RsaPublicKey::from(k).to_public_key_der(),
        }
        .map_err(|_| "Invalid signing key")?;
        Ok(der.as_bytes().to_vec())
    }
    fn sign(&self, msg: &[u8]) -> Result<Vec<u8>> {
        match self {
            Self::Ec(k) => {
                let sig: Signature = k.try_sign(msg).map_err(|_| "ECDSA signing failed")?;
                k.verifying_key()
                    .verify(msg, &sig)
                    .map_err(|_| "ECDSA signature mismatch")?;
                Ok(sig.to_der().as_bytes().to_vec())
            }
            Self::Rsa(k) => {
                let hash = Sha256::digest(msg);
                let padding = || Pkcs1v15Sign::new::<sha2::Sha256>();
                let sig = k.sign(padding(), &hash).map_err(|_| "RSA signing failed")?;
                RsaPublicKey::from(k)
                    .verify(padding(), &hash, &sig)
                    .map_err(|_| "RSA signature mismatch")?;
                Ok(sig)
            }
        }
    }
}
impl Identity {
    pub fn debug(seed: &[u8]) -> Result<Self> {
        let key = Key::Ec(SigningKey::from_slice(seed).map_err(|_| "Invalid debug key")?);
        let public = key.public()?;
        let name = seq(&[&tlv(
            0x31,
            &seq(&[&oid(&[85, 4, 3]), &tlv(12, b"YarixOS Debug")]),
        )]);
        let alg = seq(&[&oid(EC_SHA256)]);
        let validity = seq(&[&tlv(23, b"200101000000Z"), &tlv(24, b"20991231235959Z")]);
        let tbs = seq(&[&tlv(2, &[1]), &alg, &name, &validity, &name, &public]);
        let mut bits = vec![0];
        bits.extend(key.sign(&tbs)?);
        Ok(Self {
            key,
            public,
            cert: seq(&[&tbs, &alg, &tlv(3, &bits)]),
        })
    }
    pub(super) fn imported(private: &[u8], certs: &[Vec<u8>]) -> Result<Self> {
        let key = if let Ok(k) = SigningKey::from_pkcs8_der(private) {
            Key::Ec(k)
        } else {
            Key::Rsa(
                RsaPrivateKey::from_pkcs8_der(private)
                    .map_err(|_| "Expected an RSA or P-256 private key")?,
            )
        };
        let public = key.public()?;
        for cert in certs {
            let (_, _, spki) = certificate_fields(cert)?;
            if spki == public {
                return Ok(Self {
                    key,
                    public,
                    cert: cert.clone(),
                });
            }
        }
        Err("No matching certificate for the selected key".into())
    }
    fn cms(&self, sf: &[u8]) -> Result<Vec<u8>> {
        let (serial, issuer, _) = certificate_fields(&self.cert)?;
        let hash = seq(&[&oid(SHA256_OID), &[5, 0]]);
        let alg = match self.key {
            Key::Ec(_) => seq(&[&oid(EC_SHA256)]),
            Key::Rsa(_) => seq(&[&oid(RSA_OID), &[5, 0]]),
        };
        let ver = [2, 1, 1];
        let signer = seq(&[
            &ver,
            &seq(&[issuer, serial]),
            &hash,
            &alg,
            &tlv(4, &self.key.sign(sf)?),
        ]);
        let data = seq(&[&oid(b"\x2a\x86\x48\x86\xf7\x0d\x01\x07\x01")]);
        let signed = seq(&[
            &ver,
            &tlv(0x31, &hash),
            &data,
            &tlv(0xa0, &self.cert),
            &tlv(0x31, &signer),
        ]);
        Ok(seq(&[
            &oid(b"\x2a\x86\x48\x86\xf7\x0d\x01\x07\x02"),
            &tlv(0xa0, &signed),
        ]))
    }
    fn block(&self, sections: [&[u8]; 3]) -> Result<Vec<u8>> {
        const CHUNK: usize = 1 << 20;
        let count: usize = sections.iter().map(|s| s.len().div_ceil(CHUNK)).sum();
        let mut root = Sha256::new();
        root.update(&[0x5a]);
        root.update(&(count as u32).to_le_bytes());
        for s in sections {
            for c in s.chunks(CHUNK) {
                let mut h = Sha256::new();
                h.update(&[0xa5]);
                h.update(&(c.len() as u32).to_le_bytes());
                h.update(c);
                root.update(&h.finalize());
            }
        }
        let algorithm: u32 = match self.key {
            Key::Ec(_) => 0x0201,
            Key::Rsa(_) => 0x0103,
        };
        let record = |v: &[u8]| lp(&[algorithm.to_le_bytes().as_slice(), &lp(v)].concat());
        let signed = [lp(&record(&root.finalize())), lp(&lp(&self.cert)), lp(&[])].concat();
        let signer = [
            lp(&signed),
            lp(&record(&self.key.sign(&signed)?)),
            lp(&self.public),
        ]
        .concat();
        let v2 = lp(&lp(&signer));
        let size = (v2.len() as u64 + 36).to_le_bytes();
        Ok([
            size.as_slice(),
            &(v2.len() as u64 + 4).to_le_bytes(),
            &0x7109871au32.to_le_bytes(),
            &v2,
            &size,
            b"APK Sig Block 42",
        ]
        .concat())
    }
}
fn lp(s: &[u8]) -> Vec<u8> {
    [&(s.len() as u32).to_le_bytes()[..], s].concat()
}
fn certificate_fields(cert: &[u8]) -> Result<(&[u8], &[u8], &[u8])> {
    let mut outer = store::body(cert, 0x30)?;
    let mut tbs = store::body(store::take(&mut outer, 0x30)?, 0x30)?;
    if tbs.first() == Some(&0xa0) {
        store::take(&mut tbs, 0xa0)?;
    }
    let serial = store::take(&mut tbs, 2)?;
    store::take(&mut tbs, 0x30)?;
    let issuer = store::take(&mut tbs, 0x30)?;
    store::take(&mut tbs, 0x30)?;
    store::take(&mut tbs, 0x30)?;
    Ok((serial, issuer, store::take(&mut tbs, 0x30)?))
}

pub const LIMIT: usize = 96 << 20;
pub struct Writer {
    data: Vec<u8>,
    directory: Vec<u8>,
    count: u16,
    manifest: String,
    sections: String,
}
impl Default for Writer {
    fn default() -> Self {
        Self {
            data: Vec::new(),
            directory: Vec::new(),
            count: 0,
            manifest: "Manifest-Version: 1.0\r\n\r\n".into(),
            sections: String::new(),
        }
    }
}
pub fn is_signature(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.strip_prefix("META-INF/").is_some_and(|s| {
        !s.contains('/')
            && (s == "MANIFEST.MF"
                || s.starts_with("SIG-")
                || [".SF", ".RSA", ".DSA", ".EC"]
                    .iter()
                    .any(|ext| s.ends_with(ext)))
    })
}
fn validate_entry_name(name: &str) -> Result<()> {
    if name.contains('\\')
        || name.chars().any(char::is_control)
        || name.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return Err("Invalid APK entry path".into());
    }
    Ok(())
}

impl Writer {
    fn add(
        &mut self,
        name: &str,
        data: &[u8],
        size: u32,
        crc: u32,
        method: u16,
        align: usize,
    ) -> Result<()> {
        let name_len = u16::try_from(name.len()).map_err(|_| "Entry name too long")?;
        self.count = self.count.checked_add(1).ok_or("Too many entries")?;
        let pos = self.data.len();
        let pad = (align - (pos + 30 + name.len()) % align) % align;
        if self.directory.len() + pos + name.len() * 2 + data.len() + pad + 76 > LIMIT {
            return Err("APK output exceeds 96 MiB".into());
        }
        let mut fields = Vec::new();
        for n in [20u16, 0x800, method, 0, 33] {
            fields.extend(n.to_le_bytes());
        }
        for n in [crc, data.len() as u32, size] {
            fields.extend(n.to_le_bytes());
        }
        fields.extend(name_len.to_le_bytes());
        self.data.extend(0x04034b50u32.to_le_bytes());
        self.data.extend(&fields);
        self.data.extend((pad as u16).to_le_bytes());
        self.data.extend(name.as_bytes());
        self.data.resize(self.data.len() + pad, 0);
        self.data.extend(data);
        let c = &mut self.directory;
        c.extend(0x02014b50u32.to_le_bytes());
        c.extend(20u16.to_le_bytes());
        c.extend(fields);
        c.extend([0; 12]);
        c.extend((pos as u32).to_le_bytes());
        c.extend(name.as_bytes());
        Ok(())
    }
    fn manifest_entry(&mut self, name: &str, digest: &[u8]) {
        let mut section = String::new();
        let line = format!("Name: {name}");
        let mut n = 0;
        for c in line.chars() {
            if n + c.len_utf8() > 70 {
                section.push_str("\r\n ");
                n = 1;
            }
            section.push(c);
            n += c.len_utf8();
        }
        section.push_str("\r\n");
        let header = section.clone();
        let _ = write!(
            section,
            "SHA-256-Digest: {}\r\n\r\n",
            STANDARD.encode(digest)
        );
        self.manifest.push_str(&section);
        let _ = write!(
            self.sections,
            "{header}SHA-256-Digest: {}\r\n\r\n",
            STANDARD.encode(Sha256::digest(section.as_bytes()))
        );
    }
    fn stored(&mut self, name: &str, data: &[u8]) -> Result<()> {
        let mut crc = Crc32::new();
        crc.update(data);
        self.add(
            name,
            data,
            data.len() as u32,
            crc.value(),
            0,
            if name.ends_with(".so") { 16384 } else { 4 },
        )
    }
    pub fn directory(&mut self, name: &str) -> Result<()> {
        validate_entry_name(name)?;
        self.add(&format!("{name}/"), &[], 0, 0, 0, 1)
    }
    pub fn workspace_file(&mut self, name: &str, data: &[u8]) -> Result<()> {
        validate_entry_name(name)?;
        if is_signature(name) {
            return Ok(());
        }
        self.manifest_entry(name, &Sha256::digest(data));
        self.stored(name, data)
    }

    pub fn file(
        &mut self,
        name: &str,
        data: &[u8],
        baseline: &Package,
        mut read: impl FnMut(u64, &mut [u8]) -> Result<()>,
    ) -> Result<()> {
        validate_entry_name(name)?;
        let digest = Sha256::digest(data);
        let unchanged = baseline
            .entries
            .get(name)
            .is_some_and(|v| v == &hex(&digest));

        if is_signature(name) {
            return Ok(());
        }
        self.manifest_entry(name, &digest);
        if unchanged {
            let loc = &baseline.locations[name];
            if loc.compressed > LIMIT as u64 {
                return Err("Entry exceeds pack limit".into());
            }
            let mut packed = vec![0; loc.compressed as usize];
            read(loc.start, &mut packed)?;
            let align = if loc.method != 0 {
                1
            } else if name.ends_with(".so") {
                if loc.start % 65536 == 0 { 65536 } else { 16384 }
            } else {
                4
            };
            self.add(name, &packed, loc.size as u32, loc.crc, loc.method, align)
        } else {
            self.stored(name, data)
        }
    }
    pub fn finish(mut self, identity: Option<&Identity>) -> Result<Vec<u8>> {
        if let Some(id) = identity {
            let manifest = core::mem::take(&mut self.manifest);
            let sf = format!(
                "Signature-Version: 1.0\r\nX-Android-APK-Signed: 2\r\nSHA-256-Digest-Manifest: {}\r\n\r\n{}",
                STANDARD.encode(Sha256::digest(manifest.as_bytes())),
                self.sections
            );
            self.stored("META-INF/MANIFEST.MF", manifest.as_bytes())?;
            self.stored("META-INF/YARIX.SF", sf.as_bytes())?;
            let name = match id.key {
                Key::Ec(_) => "META-INF/YARIX.EC",
                Key::Rsa(_) => "META-INF/YARIX.RSA",
            };
            self.stored(name, &id.cms(sf.as_bytes())?)?;
        }
        let mut end = Vec::new();
        end.extend(0x06054b50u32.to_le_bytes());
        end.extend([0; 4]);
        end.extend(self.count.to_le_bytes());
        end.extend(self.count.to_le_bytes());
        end.extend((self.directory.len() as u32).to_le_bytes());
        end.extend((self.data.len() as u32).to_le_bytes());
        end.extend([0; 2]);
        if let Some(id) = identity {
            let block = id.block([&self.data, &self.directory, &end])?;
            self.data.extend(block);
            end[16..20].copy_from_slice(&(self.data.len() as u32).to_le_bytes());
        }
        self.data.extend(self.directory);
        self.data.extend(end);
        Ok(self.data)
    }
}
