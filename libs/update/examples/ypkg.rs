//! Usage: ypkg SEED MANIFEST ELF OUTPUT. Use pack --public-key for the corresponding public key.
use std::{env, fs, io::Write};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [seed, manifest, elf, out] = args.as_slice() else {
        return Err("expected SEED MANIFEST ELF NEW_FILE".into());
    };
    let seed = fs::read(seed)?
        .try_into()
        .map_err(|_| "expected a 32 byte seed")?;
    let key = yarixos_crypto::ed25519::SigningKey::from_seed(&seed);
    let data = fs::read(elf)?;
    let head = yarix_update::ypkg::sign(fs::read_to_string(manifest)?.trim(), &data, &key)
        .map_err(|e| format!("{e:?}"))?;
    let mut f = fs::File::create_new(out)?;
    f.write_all(&head)?;
    f.write_all(&data)?;
    f.sync_all()?;
    Ok(())
}
