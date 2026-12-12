//! Sign with a separately managed raw 32-byte Ed25519 seed.
use std::{env, fs, io::Write};
use yarixos_crypto::ed25519::SigningKey;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let seed = args.first().ok_or("missing seed file")?;
    let raw: [u8; 32] = fs::read(seed)?
        .try_into()
        .map_err(|_| "expected 32-byte seed")?;
    let key = SigningKey::from_seed(&raw);
    if let [_, flag, out] = args.as_slice()
        && flag == "--public-key"
    {
        fs::File::create_new(out)?.write_all(key.verifying_key().as_bytes())?;
        return Ok(());
    }
    let write_index = args.last().is_some_and(|a| a == "--index");
    let fields = if write_index {
        &args[..args.len() - 1]
    } else {
        args.as_slice()
    };
    let [_, name, version, elf, out] = fields else {
        return Err("usage: pack SEED NAME VERSION ELF NEW_PACKAGE or pack SEED --public-key NEW_PUBLIC_KEY".into());
    };
    let elf = fs::read(elf)?;
    let prefix =
        yarix_update::sign(name, version.parse()?, &elf, &key).map_err(|e| format!("{e:?}"))?;
    let mut file = fs::File::create_new(out)?;
    file.write_all(&prefix)?;
    if !write_index {
        file.write_all(&elf)?;
    }
    file.sync_all()?;
    Ok(())
}
