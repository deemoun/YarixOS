//! Import JKS v2 and modern PBES2/PBKDF2 PKCS #12 signing identities.
use super::*;
use sha1::{Digest, Sha1};
use zeroize::Zeroizing;
const BAD: &str = "Invalid or unsupported keystore";
fn bytes<'a>(data: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (a, b) = data.split_at_checked(n).ok_or(BAD)?;
    *data = b;
    Ok(a)
}
fn integer(data: &mut &[u8]) -> Result<u32> {
    Ok(u32::from_be_bytes(bytes(data, 4)?.try_into().unwrap()))
}
fn blob<'a>(data: &mut &'a [u8]) -> Result<&'a [u8]> {
    let n = integer(data)?;
    bytes(data, n as usize)
}
fn utf<'a>(data: &mut &'a [u8]) -> Result<&'a str> {
    let n = u16::from_be_bytes(bytes(data, 2)?.try_into().unwrap());
    core::str::from_utf8(bytes(data, n as usize)?).map_err(|_| BAD.into())
}
fn header(data: &mut &[u8], tag: u8) -> Result<usize> {
    if bytes(data, 1)?[0] != tag {
        return Err(BAD.into());
    }
    let len = bytes(data, 1)?[0];
    if len < 128 {
        return Ok(len as usize);
    }
    let n = (len & 127) as usize;
    if n == 0 || n > 4 {
        return Err(BAD.into());
    }
    Ok(bytes(data, n)?
        .iter()
        .fold(0, |a, &b| (a << 8) | b as usize))
}
pub(super) fn take<'a>(data: &mut &'a [u8], tag: u8) -> Result<&'a [u8]> {
    let start = *data;
    let n = header(data, tag)?;
    bytes(data, n)?;
    Ok(&start[..start.len() - data.len()])
}
pub(super) fn body(mut data: &[u8], tag: u8) -> Result<&[u8]> {
    let n = header(&mut data, tag)?;
    if data.len() != n {
        return Err(BAD.into());
    }
    Ok(data)
}
fn field<'a>(d: &mut &'a [u8], tag: u8) -> Result<&'a [u8]> {
    body(take(d, tag)?, tag)
}
fn utf16(s: &str) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(s.encode_utf16().flat_map(u16::to_be_bytes).collect())
}
fn sha1(parts: &[&[u8]]) -> [u8; 20] {
    let mut h = Sha1::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}
pub fn identity(data: &[u8], alias: &str, password: &str, keypass: &str) -> Result<Identity> {
    if data.len() > 4 << 20 || password.len() > 4096 || keypass.len() > 4096 {
        return Err("Keystore or password too large".into());
    }
    let keypass = if keypass.is_empty() {
        password
    } else {
        keypass
    };
    if data.starts_with(&[0xfe, 0xed, 0xfe, 0xed]) {
        jks(data, alias, password, keypass)
    } else {
        p12(data, alias, password, keypass)
    }
}
fn jks(data: &[u8], alias: &str, password: &str, keypass: &str) -> Result<Identity> {
    let (mut d, checksum) = data
        .split_at_checked(data.len().checked_sub(20).ok_or(BAD)?)
        .ok_or(BAD)?;
    if sha1(&[&utf16(password), b"Mighty Aphrodite", d]) != checksum {
        return Err("Incorrect keystore password or damaged JKS".into());
    }
    integer(&mut d)?;
    if integer(&mut d)? != 2 {
        return Err("Expected JKS version 2".into());
    }
    let count = integer(&mut d)?;
    for _ in 0..count {
        let tag = integer(&mut d)?;
        let name = utf(&mut d)?;
        bytes(&mut d, 8)?;
        if tag == 2 {
            utf(&mut d)?;
            blob(&mut d)?;
            continue;
        }
        if tag != 1 {
            return Err(BAD.into());
        }
        let mut info = body(blob(&mut d)?, 0x30)?;
        let alg = field(&mut info, 0x30)?;
        let protected = field(&mut info, 4)?;
        let mut certs = Vec::new();
        for _ in 0..integer(&mut d)? {
            utf(&mut d)?;
            certs.push(blob(&mut d)?.to_vec());
        }
        if !name.eq_ignore_ascii_case(alias) {
            continue;
        }
        let mut alg = alg;
        if field(&mut alg, 6)? != b"\x2b\x06\x01\x04\x01\x2a\x02\x11\x01\x01"
            || protected.len() < 40
        {
            return Err(BAD.into());
        }
        let keypass = utf16(keypass);
        let mut stream: [u8; 20] = protected[..20].try_into().unwrap();
        let mut plain = Zeroizing::new(Vec::new());
        for c in protected[20..protected.len() - 20].chunks(20) {
            stream = sha1(&[&keypass, &stream]);
            plain.extend(c.iter().zip(stream).map(|(a, b)| a ^ b));
        }
        if sha1(&[&keypass, &plain]) != protected[protected.len() - 20..] {
            return Err("Incorrect key password".into());
        }
        return Identity::imported(&plain, &certs);
    }
    Err("Key alias not found".into())
}
const DATA: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x07\x01";
const ENC: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x07\x06";
const SHROUDED: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x0c\x0a\x01\x02";
const CERT: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x0c\x0a\x01\x03";
const FRIENDLY: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x09\x14";
fn content<'a>(d: &mut &'a [u8]) -> Result<(&'a [u8], &'a [u8])> {
    let mut seq = field(d, 0x30)?;
    Ok((field(&mut seq, 6)?, field(&mut seq, 0xa0)?))
}
fn decrypt(alg: &[u8], data: &[u8], pw: &str) -> Result<Zeroizing<Vec<u8>>> {
    let scheme =
        pkcs5::EncryptionScheme::try_from(alg).map_err(|_| "Unsupported PKCS #12 encryption")?;
    let params = scheme
        .pbes2()
        .and_then(|p| p.kdf.pbkdf2())
        .ok_or("Expected PBES2/PBKDF2")?;
    if params.iteration_count == 0 || params.iteration_count > 1_000_000 {
        return Err("Unsupported iteration count".into());
    }
    scheme
        .decrypt(pw.as_bytes(), data)
        .map(Zeroizing::new)
        .map_err(|_| "Incorrect password or damaged encrypted data".into())
}
fn friendly(mut attrs: &[u8]) -> Result<String> {
    if attrs.is_empty() {
        return Ok(String::new());
    }
    let mut set = field(&mut attrs, 0x31)?;
    while !set.is_empty() {
        let mut a = field(&mut set, 0x30)?;
        if field(&mut a, 6)? != FRIENDLY {
            continue;
        }
        let mut values = field(&mut a, 0x31)?;
        let s = field(&mut values, 0x1e)?;
        let units = s
            .chunks_exact(2)
            .map(|p| u16::from_be_bytes([p[0], p[1]]))
            .collect::<Vec<_>>();
        return String::from_utf16(&units).map_err(|_| BAD.into());
    }
    Ok(String::new())
}
fn mac_check(mut mac: &[u8], data: &[u8], pw: &str) -> Result<()> {
    let mut dig = field(&mut mac, 0x30)?;
    let mut alg = field(&mut dig, 0x30)?;
    if field(&mut alg, 6)? != super::SHA256_OID {
        return Err("Expected SHA-256 PKCS #12 integrity MAC".into());
    }
    let expected = field(&mut dig, 4)?;
    let salt = field(&mut mac, 4)?;
    let rounds = if mac.is_empty() {
        1
    } else {
        let i = field(&mut mac, 2)?;
        if i.len() > 4 {
            return Err(BAD.into());
        }
        i.iter().fold(0u32, |a, &b| (a << 8) | u32::from(b))
    };
    if rounds == 0 || rounds > 1_000_000 || salt.is_empty() {
        return Err(BAD.into());
    }
    // PKCS #12 appendix B, ID=3; SHA-256 MAC keys require only the first block.
    let mut pass = utf16(pw);
    pass.extend([0, 0]);
    let mut hash = Sha256::new();
    hash.update(&[3; 64]);
    for input in [salt, pass.as_slice()] {
        for i in 0..input.len().next_multiple_of(64) {
            hash.update(&[input[i % input.len()]]);
        }
    }
    let mut key = Zeroizing::new(hash.finalize());
    for _ in 1..rounds {
        *key = Sha256::digest(&key[..]);
    }
    let mut mac = yarixos_crypto::mac::hmac::HmacSha256::new(&key[..]);
    mac.update(data);
    mac.verify(expected)
        .map_err(|_| "Incorrect keystore password or damaged PKCS #12".into())
}
fn p12(data: &[u8], alias: &str, password: &str, keypass: &str) -> Result<Identity> {
    let mut pfx = body(data, 0x30)?;
    if field(&mut pfx, 2)? != [3] {
        return Err(BAD.into());
    }
    let (kind, wrapped) = content(&mut pfx)?;
    if kind != DATA {
        return Err(BAD.into());
    }
    let auth = body(wrapped, 4)?;
    mac_check(field(&mut pfx, 0x30)?, auth, password)?;
    let mut safes = body(auth, 0x30)?;
    let mut key = None;
    let mut certs = Vec::new();
    while !safes.is_empty() {
        let (kind, payload) = content(&mut safes)?;
        let decoded;
        let safe = if kind == DATA {
            body(payload, 4)?
        } else if kind == ENC {
            let mut enc = body(payload, 0x30)?;
            field(&mut enc, 2)?;
            let mut info = field(&mut enc, 0x30)?;
            if field(&mut info, 6)? != DATA {
                return Err(BAD.into());
            }
            decoded = decrypt(take(&mut info, 0x30)?, field(&mut info, 0x80)?, password)?;
            &decoded
        } else {
            return Err(BAD.into());
        };
        let mut bags = body(safe, 0x30)?;
        while !bags.is_empty() {
            let mut bag = field(&mut bags, 0x30)?;
            let kind = field(&mut bag, 6)?;
            let val = field(&mut bag, 0xa0)?;
            if kind == CERT {
                let mut c = body(val, 0x30)?;
                field(&mut c, 6)?;
                certs.push(body(field(&mut c, 0xa0)?, 4)?.to_vec());
            } else if kind == SHROUDED && friendly(bag)?.eq_ignore_ascii_case(alias) {
                if key.is_some() {
                    return Err("Ambiguous key alias".into());
                }
                let mut k = body(val, 0x30)?;
                key = Some(decrypt(take(&mut k, 0x30)?, field(&mut k, 4)?, keypass)?);
            }
        }
    }
    Identity::imported(&key.ok_or("Key alias not found")?, &certs)
}
