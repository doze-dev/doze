//! Standard base64 (RFC 4648, with `=` padding), for a file's bytes in a `chunk` answer ([`crate::files`]). By
//! hand: the agent in the VM links this crate, and its size is held to a line a crate for this would move.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// The text of `bytes`.
#[must_use]
pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let b = |i: usize| u32::from(group.get(i).copied().unwrap_or(0));
        let n = b(0) << 16 | b(1) << 8 | b(2);
        for (at, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if at <= group.len() {
                let index = usize::try_from(n >> shift & 63).unwrap_or(0);
                out.push(char::from(ALPHABET.get(index).copied().unwrap_or(b'A')));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn value(c: u8) -> Option<u32> {
    let v = match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    };
    Some(u32::from(v))
}

/// The bytes of `text`.
///
/// # Errors
/// A length that is not a multiple of four, a character outside the alphabet, padding anywhere but at the end, or
/// bits after the last byte that are not zero (so each text has one decoding and one encoding).
pub(crate) fn decode(text: &str) -> Result<Vec<u8>, &'static str> {
    let text = text.as_bytes();
    if !text.len().is_multiple_of(4) {
        return Err("base64 of a length that is not a multiple of 4");
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let groups = text.len() / 4;
    for (g, group) in text.chunks(4).enumerate() {
        let pad = group.iter().rev().take_while(|c| **c == b'=').count();
        if pad > 2 || (pad > 0 && g + 1 != groups) {
            return Err("base64 with padding in the middle");
        }
        let mut n = 0u32;
        for (i, c) in group.iter().enumerate() {
            let v = if i >= 4 - pad {
                0
            } else {
                value(*c).ok_or("a character that is not base64")?
            };
            n = n << 6 | v;
        }
        let [_, a, b, c] = n.to_be_bytes();
        let keep = 3 - pad;
        if (pad == 1 && c != 0) || (pad == 2 && (b != 0 || c != 0)) {
            return Err("base64 with bits after its last byte");
        }
        out.extend_from_slice([a, b, c].get(..keep).unwrap_or_default());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{decode, encode};
    use proptest::prelude::*;

    #[test]
    fn the_rfc_vectors_read_both_ways() {
        for (bytes, text) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(encode(bytes.as_bytes()), text);
            assert_eq!(decode(text).unwrap(), bytes.as_bytes());
        }
        assert_eq!(encode(&[0, 0xff, b'\n']), "AP8K");
    }

    #[test]
    fn what_is_not_base64_is_refused() {
        for bad in [
            "*", "Zg=", "Zg", "Z===", "Zh==", "Zm9=", "Zg==Zg==", "=Zg=", "Zm 9v", "Zm9v\n",
        ] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }

    proptest! {
        #[test]
        fn any_bytes_come_back(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
            prop_assert_eq!(decode(&encode(&bytes)).unwrap(), bytes);
        }

        #[test]
        fn any_text_decodes_or_is_refused_and_what_decodes_encodes_back(text in "[A-Za-z0-9+/=*]{0,40}") {
            if let Ok(bytes) = decode(&text) {
                prop_assert_eq!(encode(&bytes), text);
            }
        }
    }
}
