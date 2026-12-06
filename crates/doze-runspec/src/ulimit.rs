use serde::{Deserialize, Serialize};

use crate::Error;
use crate::error::parse_int_error;

/// One resource limit of the process: `nofile=1024:2048`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ulimit {
    /// Docker's name for it (`nofile`, `nproc`, ...).
    pub name: String,
    /// The soft limit; -1 is unlimited.
    pub soft: i64,
    /// The hard limit; -1 is unlimited.
    pub hard: i64,
}

/// Docker's names and the Linux `RLIMIT_*` number of each.
const NAMES: &[(&str, u32)] = &[
    ("cpu", 0),
    ("fsize", 1),
    ("data", 2),
    ("stack", 3),
    ("core", 4),
    ("rss", 5),
    ("nproc", 6),
    ("nofile", 7),
    ("memlock", 8),
    ("locks", 10),
    ("sigpending", 11),
    ("msgqueue", 12),
    ("nice", 13),
    ("rtprio", 14),
    ("rttime", 15),
];

impl Ulimit {
    /// The `RLIMIT_*` number to give `setrlimit(2)`, or `None` for a name Docker does not know.
    #[must_use]
    pub fn resource(&self) -> Option<u32> {
        NAMES
            .iter()
            .find(|(name, _)| *name == self.name)
            .map(|(_, number)| *number)
    }
}

/// Reads `name=soft[:hard]` as Docker's `go-units` does. With one value the hard limit is the soft limit.
///
/// # Errors
/// No `=`, an unknown name, more than two values, a value that is not a number, or a soft limit above the hard one;
/// each in Docker's wording.
pub fn parse_ulimit(text: &str) -> Result<Ulimit, Error> {
    let Some((name, values)) = text.split_once('=') else {
        return Err(Error::invalid(format!("invalid ulimit argument: {text}")));
    };
    if !NAMES.iter().any(|(known, _)| *known == name) {
        return Err(Error::invalid(format!("invalid ulimit type: {name}")));
    }
    let number = |v: &str| {
        v.parse::<i64>()
            .map_err(|_| Error::invalid(parse_int_error(v)))
    };
    let parts: Vec<&str> = values.split(':').collect();
    let (soft, hard) = match parts.as_slice() {
        [soft] => {
            let soft = number(soft)?;
            (soft, soft)
        }
        [soft, hard] => {
            let hard = number(hard)?;
            (number(soft)?, hard)
        }
        _ => {
            return Err(Error::invalid(format!(
                "too many limit value arguments - {values}, can only have up to two"
            )));
        }
    };
    check_order(soft, hard)?;
    Ok(Ulimit {
        name: name.to_owned(),
        soft,
        hard,
    })
}

fn check_order(soft: i64, hard: i64) -> Result<(), Error> {
    const HEAD: &str = "ulimit soft limit must be less than or equal to hard limit";
    if hard == -1 {
        return Ok(());
    }
    if soft == -1 {
        return Err(Error::invalid(format!(
            "{HEAD}: soft: -1 (unlimited), hard: {hard}"
        )));
    }
    if soft > hard {
        return Err(Error::invalid(format!("{HEAD}: {soft} > {hard}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_soft_and_hard() {
        let u = parse_ulimit("nofile=1024:2048").unwrap();
        assert_eq!((u.name.as_str(), u.soft, u.hard), ("nofile", 1024, 2048));
        assert_eq!(u.resource(), Some(7));
        let u = parse_ulimit("nproc=512").unwrap();
        assert_eq!((u.soft, u.hard), (512, 512));
        let u = parse_ulimit("core=-1").unwrap();
        assert_eq!((u.soft, u.hard), (-1, -1));
        assert_eq!(parse_ulimit("memlock=5:-1").unwrap().hard, -1);
    }

    #[test]
    fn errors_are_dockers() {
        for (text, want) in [
            ("nofile", "invalid ulimit argument: nofile"),
            ("files=10", "invalid ulimit type: files"),
            (
                "nofile=1:2:3",
                "too many limit value arguments - 1:2:3, can only have up to two",
            ),
            (
                "nofile=10:5",
                "ulimit soft limit must be less than or equal to hard limit: 10 > 5",
            ),
            (
                "nofile=-1:5",
                "ulimit soft limit must be less than or equal to hard limit: soft: -1 (unlimited), hard: 5",
            ),
            (
                "nofile=abc",
                "strconv.ParseInt: parsing \"abc\": invalid syntax",
            ),
            ("nofile=", "strconv.ParseInt: parsing \"\": invalid syntax"),
        ] {
            assert_eq!(parse_ulimit(text).unwrap_err().to_string(), want);
        }
    }
}
