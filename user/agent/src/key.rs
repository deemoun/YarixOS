//! Storing the API key: `/key status|set|remove` in a session and `agent key ...` on the
//! command line, both only with access to the secret store (the launcher's Agent entry).
//!
//! The key is typed or pasted at a hidden prompt (no echo, no line editor, no history), kept in
//! an erasing buffer, checked, written into the store as a record bound to its origin, and
//! erased. It never reaches the output, the session log, an argument or an error message;
//! `status` shows the provider, the origin and the first 8 hex digits of the key's SHA-256.

use alloc::format;
use alloc::string::String;

use yarixos_agent::ProviderId;
use yarixos_agent::keystore::{self, Origin};
use yarixos_rt::secret::{self, SecretBuf, SecretKeeper};

use crate::term::{In, Out, Reply};

pub const NO_ACCESS: &str = "no access to the key store: only the agent started from the launcher's Agent entry can read or store a key (not one started in a terminal, over SSH or on the serial console)";

const USAGE: &str = "usage: key status | key set anthropic|deepseek [https://host[:port]] | key remove anthropic|deepseek | key set/remove wifi|bluetooth";

/// One line per provider (never the key).
pub fn status(k: &SecretKeeper) -> String {
    let mut s = String::new();
    for p in [ProviderId::Anthropic, ProviderId::DeepSeek] {
        let name = keystore::record_name(p);
        let line = match k.read(name) {
            Ok(buf) => match keystore::parse(buf.as_slice(), name) {
                Ok(r) => format!(
                    "{name}: key stored, sent only to {}, SHA-256 {}",
                    r.origin,
                    keystore::fingerprint(r.key)
                ),
                Err(e) => {
                    format!("{name}: the stored record is damaged ({e}); store the key again")
                }
            },
            Err(yarixos_rt::Error::NOT_FOUND) => format!("{name}: no key stored"),
            Err(e) => format!("{name}: {}", secret::error_text(e)),
        };
        s.push_str(&line);
        s.push('\n');
    }
    s
}

/// What a `key` command line asks for.
pub enum Cmd {
    Status,
    Wifi(bool),
    Bluetooth(bool),
    Set(ProviderId, Origin, bool),
    Remove(ProviderId),
}

/// Parses `status`, `set PROVIDER [ORIGIN]`, `remove PROVIDER` (`--yes` anywhere skips the
/// confirmations).
pub fn parse(words: &[&str]) -> Result<(Cmd, bool), String> {
    let yes = words.iter().any(|w| *w == "--yes" || *w == "-y");
    let w: alloc::vec::Vec<&str> = words
        .iter()
        .copied()
        .filter(|w| *w != "--yes" && *w != "-y")
        .collect();
    let provider = |s: Option<&&str>| -> Result<ProviderId, String> {
        match s.copied() {
            Some("anthropic") => Ok(ProviderId::Anthropic),
            Some("deepseek") => Ok(ProviderId::DeepSeek),
            _ => Err(String::from(USAGE)),
        }
    };
    match w.first().copied() {
        Some("set" | "remove") if w.len() == 2 && w[1] == "wifi" => {
            Ok((Cmd::Wifi(w[0] == "set"), yes))
        }
        Some("set" | "remove") if w.len() == 2 && w[1] == "bluetooth" => {
            Ok((Cmd::Bluetooth(w[0] == "set"), yes))
        }
        Some("status") if w.len() == 1 => Ok((Cmd::Status, yes)),
        Some("set") if w.len() == 2 || w.len() == 3 => {
            let p = provider(w.get(1))?;
            let (origin, custom) = match w.get(2) {
                Some(o) => {
                    let o = Origin::parse(o).map_err(String::from)?;
                    let custom = !o.is_default_for(p);
                    (o, custom)
                }
                None => (Origin::default_for(p), false),
            };
            Ok((Cmd::Set(p, origin, custom), yes))
        }
        Some("remove") if w.len() == 2 => Ok((Cmd::Remove(provider(w.get(1))?), yes)),
        _ => Err(String::from(USAGE)),
    }
}

/// Asks a yes/no question; `true` for a line `y` or `yes` typed after it is shown (see
/// `main.rs`'s `ask`: the whole line is the answer, a paste never is one).
fn confirm(input: &mut In, out: &mut Out, q: &str) -> bool {
    loop {
        out.flush();
        let gone = input.discard_typeahead().is_some();
        out.str(q);
        out.str(" [y]es / [n]o, then Enter: ");
        if gone {
            out.str("^C\n");
            return false;
        }
        let why = match input.read_answer(out) {
            None => return false,
            Some(Reply::Paste) => "a paste is not an answer",
            Some(Reply::Line(l)) => match l.trim().to_ascii_lowercase().as_str() {
                "y" | "yes" => return true,
                "n" | "no" => return false,
                _ => "not an answer",
            },
        };
        out.str(&format!("{why}: type y or n, then Enter\n"));
    }
}

/// Runs one command; returns the text to show (or an error message).
pub fn run(
    k: &SecretKeeper,
    cmd: Cmd,
    yes: bool,
    input: &mut In,
    out: &mut Out,
) -> Result<String, String> {
    match cmd {
        Cmd::Bluetooth(set) => {
            if set {
                out.str("Legacy Bluetooth PIN (hidden): ");
                let pin = input.read_secret(out, 16).ok_or("Cancelled")?;
                if !(1..=16).contains(&pin.as_slice().len())
                    || !pin.as_slice().iter().all(u8::is_ascii_digit)
                {
                    return Err(String::from("Expected 1 to 16 digits"));
                }
                k.write("bt_pin", pin.as_slice())
                    .map_err(|e| String::from(secret::error_text(e)))?;
            } else {
                if !yes && !confirm(input, out, "Remove Bluetooth PIN?") {
                    return Ok(String::from("Cancelled."));
                }
                k.remove("bt_pin")
                    .map_err(|e| String::from(secret::error_text(e)))?;
            }
            Ok(String::from("Bluetooth PIN updated. Reboot to apply.\n"))
        }
        Cmd::Wifi(set) => {
            if !set {
                if !yes && !confirm(input, out, "Remove the saved Wi-Fi profile?") {
                    return Ok(String::from("Cancelled.\n"));
                }
                k.remove("wifi")
                    .map_err(|e| String::from(secret::error_text(e)))?;
                return Ok(String::from(
                    "Wi-Fi profile removed. Reboot to disconnect.\n",
                ));
            }
            out.str("Wi-Fi SSID (hidden): ");
            let ssid = input.read_secret(out, 32).ok_or("Cancelled")?;
            if !(1..=32).contains(&ssid.as_slice().len()) {
                return Err(String::from("Invalid SSID length"));
            }
            out.str("WPA2 passphrase (hidden): ");
            let key = input.read_secret(out, 63).ok_or("Cancelled")?;
            if !(8..=63).contains(&key.as_slice().len())
                || !key.as_slice().iter().all(|c| matches!(c, 32..=126))
            {
                return Err(String::from("Expected 8 to 63 printable ASCII characters"));
            }
            let mut record = SecretBuf::with_capacity(96);
            if !record.push(&[ssid.as_slice().len() as u8])
                || !record.push(ssid.as_slice())
                || !record.push(key.as_slice())
            {
                return Err(String::from("Profile too large"));
            }
            k.write("wifi", record.as_slice())
                .map_err(|e| String::from(secret::error_text(e)))?;
            Ok(String::from(
                "Saved one WPA2 profile. Reboot with pi-wifi to join.\n",
            ))
        }
        Cmd::Status => Ok(status(k)),
        Cmd::Remove(p) => {
            let name = keystore::record_name(p);
            if !yes && !confirm(input, out, &format!("remove the stored {name} key?")) {
                return Ok(String::from("nothing removed\n"));
            }
            match k.remove(name) {
                Ok(()) => Ok(format!("removed the stored {name} key\n")),
                Err(yarixos_rt::Error::NOT_FOUND) => Ok(format!("no {name} key was stored\n")),
                Err(e) => Err(format!("cannot remove the key: {}", secret::error_text(e))),
            }
        }
        Cmd::Set(p, origin, custom) => {
            let name = keystore::record_name(p);
            if custom
                && !yes
                && !confirm(
                    input,
                    out,
                    &format!(
                        "store the {name} key, to be sent only to {origin} (not the provider's own {})?",
                        Origin::default_for(p)
                    ),
                )
            {
                return Ok(String::from("nothing stored\n"));
            }
            out.str(&format!(
                "{name} API key (typing is hidden; Enter stores it, Ctrl-C cancels): "
            ));
            let Some(key) = input.read_secret(out, keystore::KEY_MAX) else {
                return Ok(String::from("cancelled: nothing stored\n"));
            };
            store(k, p, &origin, &key)
        }
    }
}

/// Writes the record for `key`.
pub fn store(
    k: &SecretKeeper,
    p: ProviderId,
    origin: &Origin,
    key: &SecretBuf,
) -> Result<String, String> {
    let name = keystore::record_name(p);
    keystore::check_key(key.as_slice()).map_err(|e| format!("not stored: {e}"))?;
    let mut rec = SecretBuf::with_capacity(keystore::record_len(p, origin, key.as_slice()));
    keystore::encode(p, origin, key.as_slice(), rec.vec_mut())
        .map_err(|e| format!("not stored: {e}"))?;
    k.write(name, rec.as_slice())
        .map_err(|e| format!("cannot store the key: {}", secret::error_text(e)))?;
    let warn = if p == ProviderId::Anthropic && !key.as_slice().starts_with(b"sk-ant-") {
        "\n(note: Anthropic keys usually start with sk-ant-)"
    } else {
        ""
    };
    Ok(format!(
        "stored the {name} key (SHA-256 {}), sent only to {origin}; the agent uses it from its next start{warn}\n",
        keystore::fingerprint(key.as_slice())
    ))
}
