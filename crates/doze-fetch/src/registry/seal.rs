//! An index's seal: its last line, the registry's signature over every byte before it (doze-registry
//! `scripts/seal.mjs`).
//!
//! It is over the file as it is served and not over fields read out of it, so nothing in the file is outside it, a
//! field this doze does not know included, and there is no second form of the index that two languages must agree on.
//! Only what the seal is over is read ([`open`]): a line added after it is no part of the index.

use super::signed::{self, Refused};
use ed25519_dalek::VerifyingKey;

/// What is signed starts with these words. An artifact's signature is over a bare SHA-256 that a module's release
/// states; without them, one could be passed off as the seal of an index.
const WORDS: &str = "doze index ";
const LINE: &[u8] = b"seal: ";

/// What the registry signs to seal `text`.
pub fn message(text: &[u8]) -> String {
    format!("{WORDS}{}", signed::sha256_hex(text))
}

// fuzz:parser fuzz_seal
/// The bytes a file's seal is over, and the seal; `None` when its last line is not one.
pub fn split(file: &[u8]) -> Option<(&[u8], &str)> {
    let lines = file.strip_suffix(b"\n")?;
    let end = lines.iter().rposition(|b| *b == b'\n')?;
    let (text, last) = lines.split_at_checked(end.checked_add(1)?)?;
    let sig = std::str::from_utf8(last.strip_prefix(LINE)?).ok()?;
    Some((text, sig))
}

/// The sealed text of a file, once its seal is checked against the registry key.
pub fn open<'a>(file: &'a [u8], key: &VerifyingKey) -> Result<&'a [u8], Refused> {
    let (text, sig) = split(file).ok_or(Refused::Unsealed)?;
    signed::verify_message(key, &message(text), sig)?;
    Ok(text)
}
