//! Paths inside a layer: made relative and plain, or refused.

use crate::error::Error;

const MAX_PATH: usize = 4096;
const MAX_COMPONENT: usize = 255;
const WHITEOUT: &[u8] = b".wh.";
const OPAQUE: &[u8] = b".wh..wh..opq";

/// `./usr//bin/` as `usr/bin`. Leading slashes go (an image path is always inside the image); `.` components go; a
/// `..` component, a NUL or an over-long name is refused, since no honest layer has one.
pub(super) fn clean(raw: &[u8]) -> Result<Vec<u8>, Error> {
    let shown =
        || String::from_utf8_lossy(raw.get(..raw.len().min(100)).unwrap_or_default()).into_owned();
    if raw.len() > MAX_PATH || raw.contains(&0) {
        return Err(Error::BadLayer(format!(
            "path too long or with a NUL: {:?}",
            shown()
        )));
    }
    let mut out = Vec::with_capacity(raw.len());
    for part in raw.split(|b| *b == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                return Err(Error::BadLayer(format!(
                    "path leaves the image: {:?}",
                    shown()
                )));
            }
            _ if part.len() > MAX_COMPONENT => {
                return Err(Error::BadLayer(format!("name too long: {:?}", shown())));
            }
            _ => {
                if !out.is_empty() {
                    out.push(b'/');
                }
                out.extend_from_slice(part);
            }
        }
    }
    Ok(out)
}

/// What the last component of a path says about lower layers.
pub(super) enum Marker {
    /// An ordinary entry.
    None,
    /// This path is gone.
    Whiteout(Vec<u8>),
    /// This directory hides what is below it.
    Opaque(Vec<u8>),
    /// A `.wh..wh.` name other than the opaque marker: aufs's own files, which mean nothing here.
    Bookkeeping,
}

pub(super) fn whiteout(path: &[u8]) -> Marker {
    let split = path.iter().rposition(|b| *b == b'/');
    let (dir, name) = match split {
        Some(i) => (
            path.get(..i).unwrap_or_default(),
            path.get(i + 1..).unwrap_or_default(),
        ),
        None => (&[][..], path),
    };
    if name == OPAQUE {
        return Marker::Opaque(dir.to_vec());
    }
    match name.strip_prefix(WHITEOUT) {
        None => Marker::None,
        Some(rest) if rest.is_empty() || rest.starts_with(WHITEOUT) => Marker::Bookkeeping,
        Some(rest) => {
            let mut gone = dir.to_vec();
            if !gone.is_empty() {
                gone.push(b'/');
            }
            gone.extend_from_slice(rest);
            Marker::Whiteout(gone)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans() {
        for (raw, want) in [
            ("usr/bin/env", "usr/bin/env"),
            ("./usr/bin/", "usr/bin"),
            ("/etc/passwd", "etc/passwd"),
            ("//a/./b//c", "a/b/c"),
            ("./", ""),
            ("", ""),
            ("a/...", "a/..."),
            ("..a/b..", "..a/b.."),
        ] {
            assert_eq!(clean(raw.as_bytes()).unwrap(), want.as_bytes(), "{raw}");
        }
    }

    #[test]
    fn refuses() {
        for raw in ["..", "../etc/passwd", "a/../../b", "a/..", "/..", "a\0b"] {
            assert!(clean(raw.as_bytes()).is_err(), "{raw}");
        }
        assert!(clean(&vec![b'a'; 256]).is_err());
        assert!(clean(&vec![b'a'; 255]).is_ok());
        assert!(clean("a/".repeat(2100).as_bytes()).is_err());
    }

    fn gone(path: &[u8]) -> Option<Vec<u8>> {
        match whiteout(path) {
            Marker::Whiteout(p) => Some(p),
            _ => None,
        }
    }

    fn opaque(path: &[u8]) -> Option<Vec<u8>> {
        match whiteout(path) {
            Marker::Opaque(p) => Some(p),
            _ => None,
        }
    }

    #[test]
    fn whiteouts() {
        assert_eq!(gone(b"usr/.wh.old").unwrap(), b"usr/old");
        assert_eq!(gone(b".wh.top").unwrap(), b"top");
        assert_eq!(opaque(b"var/cache/.wh..wh..opq").unwrap(), b"var/cache");
        assert_eq!(opaque(b".wh..wh..opq").unwrap(), b"");
    }

    #[test]
    fn not_whiteouts() {
        assert!(matches!(whiteout(b"usr/bin/env"), Marker::None));
        assert!(matches!(whiteout(b".wh.dir/file"), Marker::None));
        assert!(matches!(whiteout(b".wh..wh.plnk"), Marker::Bookkeeping));
        assert!(matches!(whiteout(b"a/.wh."), Marker::Bookkeeping));
    }
}
