/// What can be wrong with a request. The text of each is Docker's own wording where Docker has one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The request is malformed or asks for a combination that cannot be; Docker answers 400 with this text.
    #[error("{0}")]
    Invalid(String),
    /// A user or group that the image's `/etc/passwd` or `/etc/group` does not have.
    #[error("{0}")]
    User(String),
    /// The command cannot be started. `exit_code` is what `docker run` exits with (126 or 127).
    #[error("{message}")]
    Exec {
        /// The text, as Go's `os/exec` words it.
        message: String,
        /// 127 for "not found", 126 for "found but cannot run".
        exit_code: u8,
    },
    /// Docker accepts this and Doze Containers does not.
    #[error("{0}")]
    Unsupported(String),
}

impl Error {
    pub(crate) fn invalid(text: impl Into<String>) -> Self {
        Self::Invalid(text.into())
    }
}

/// The text Go's `strconv.ParseInt` fails with, which Docker passes through unchanged.
pub(crate) fn parse_int_error(text: &str) -> String {
    use std::num::IntErrorKind::{NegOverflow, PosOverflow};
    let why = match text.parse::<i64>() {
        Err(e) if matches!(e.kind(), PosOverflow | NegOverflow) => "value out of range",
        _ => "invalid syntax",
    };
    format!("strconv.ParseInt: parsing {text:?}: {why}")
}

/// Go's `path.Clean` for a slash-separated path: no `.`, no empty parts, `..` resolved by text alone.
pub(crate) fn clean_path(path: &str) -> String {
    let rooted = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|last| *last != "..") {
                    parts.pop();
                } else if !rooted {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    match (rooted, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".to_owned(),
        (false, false) => joined,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_path_follows_go() {
        for (input, want) in [
            ("/", "/"),
            ("/a/b/", "/a/b"),
            ("/a//b/./c", "/a/b/c"),
            ("/a/../b", "/b"),
            ("/../..", "/"),
            ("a/../..", ".."),
            ("", "."),
            ("./a", "a"),
        ] {
            assert_eq!(clean_path(input), want, "{input}");
        }
    }

    #[test]
    fn parse_int_errors_read_as_gos() {
        assert_eq!(
            parse_int_error("x"),
            "strconv.ParseInt: parsing \"x\": invalid syntax"
        );
        assert_eq!(
            parse_int_error("99999999999999999999"),
            "strconv.ParseInt: parsing \"99999999999999999999\": value out of range"
        );
    }
}
