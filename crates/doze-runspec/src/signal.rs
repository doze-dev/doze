use std::fmt;

use serde::{Deserialize, Serialize};

use crate::Error;

/// A Linux signal number. arm64 and amd64 number signals alike, so one table serves both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Signal(u8);

/// The names Docker knows, in its `SignalMap`. A number's first name here is the one it prints as.
const NAMES: &[(&str, u8)] = &[
    ("HUP", 1),
    ("INT", 2),
    ("QUIT", 3),
    ("ILL", 4),
    ("TRAP", 5),
    ("ABRT", 6),
    ("IOT", 6),
    ("BUS", 7),
    ("FPE", 8),
    ("KILL", 9),
    ("USR1", 10),
    ("SEGV", 11),
    ("USR2", 12),
    ("PIPE", 13),
    ("ALRM", 14),
    ("TERM", 15),
    ("STKFLT", 16),
    ("CHLD", 17),
    ("CLD", 17),
    ("CONT", 18),
    ("STOP", 19),
    ("TSTP", 20),
    ("TTIN", 21),
    ("TTOU", 22),
    ("URG", 23),
    ("XCPU", 24),
    ("XFSZ", 25),
    ("VTALRM", 26),
    ("PROF", 27),
    ("WINCH", 28),
    ("IO", 29),
    ("POLL", 29),
    ("PWR", 30),
    ("SYS", 31),
];

const RTMIN: u8 = 34;
const RTMAX: u8 = 64;

impl Signal {
    /// SIGTERM, the default stop signal.
    pub const TERM: Self = Self(15);
    /// SIGKILL.
    pub const KILL: Self = Self(9);

    /// The number to give `kill(2)`.
    #[must_use]
    pub fn number(self) -> u8 {
        self.0
    }

    /// The name: `SIGTERM`, `SIGRTMIN+3`, or the bare number for the two that have none (32 and 33).
    #[must_use]
    pub fn name(self) -> String {
        if let Some((name, _)) = NAMES.iter().find(|(_, n)| *n == self.0) {
            return format!("SIG{name}");
        }
        match self.0 {
            RTMIN => "SIGRTMIN".to_owned(),
            RTMAX => "SIGRTMAX".to_owned(),
            n if n > RTMIN && n <= RTMIN + 15 => format!("SIGRTMIN+{}", n - RTMIN),
            n if n > RTMIN + 15 && n < RTMAX => format!("SIGRTMAX-{}", RTMAX - n),
            n => n.to_string(),
        }
    }
}

impl fmt::Display for Signal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

/// Reads a signal as Docker does: a number, or a name in any case with or without `SIG` (`SIGTERM`, `term`, `15`,
/// `SIGRTMIN+3`, `RTMAX-1`).
///
/// # Errors
/// `invalid signal: <text>` for a name Docker does not know, zero, or a number outside 1 to 64.
pub fn parse_signal(raw: &str) -> Result<Signal, Error> {
    let bad = || Error::invalid(format!("invalid signal: {}", clip(raw)));
    if let Ok(number) = raw.parse::<i64>() {
        return match u8::try_from(number) {
            Ok(n) if (1..=RTMAX).contains(&n) => Ok(Signal(n)),
            _ => Err(bad()),
        };
    }
    let upper = raw.to_uppercase();
    let name = upper.strip_prefix("SIG").unwrap_or(&upper);
    if let Some((_, n)) = NAMES.iter().find(|(known, _)| *known == name) {
        return Ok(Signal(*n));
    }
    real_time(name).map(Signal).ok_or_else(bad)
}

/// `RTMIN`, `RTMIN+1` to `RTMIN+15`, `RTMAX-14` to `RTMAX-1`, `RTMAX`: exactly the spellings in Docker's table.
fn real_time(name: &str) -> Option<u8> {
    let plain = |digits: &str| digits.bytes().all(|b| b.is_ascii_digit());
    if name == "RTMIN" {
        return Some(RTMIN);
    }
    if name == "RTMAX" {
        return Some(RTMAX);
    }
    if let Some(offset) = name.strip_prefix("RTMIN+").filter(|d| plain(d)) {
        let n: u8 = offset.parse().ok()?;
        return (1..=15).contains(&n).then(|| RTMIN + n);
    }
    let offset = name.strip_prefix("RTMAX-").filter(|d| plain(d))?;
    let n: u8 = offset.parse().ok()?;
    (1..=14).contains(&n).then(|| RTMAX - n)
}

pub(crate) fn clip(text: &str) -> String {
    text.chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_numbers_and_real_time() {
        for (text, want) in [
            ("SIGTERM", 15),
            ("term", 15),
            ("15", 15),
            ("sigKill", 9),
            ("SIGRTMIN", 34),
            ("SIGRTMIN+3", 37),
            ("rtmin+15", 49),
            ("RTMAX-14", 50),
            ("SIGRTMAX", 64),
            ("IOT", 6),
            ("POLL", 29),
            ("SIGQUIT", 3),
            ("WINCH", 28),
            ("64", 64),
        ] {
            assert_eq!(parse_signal(text).unwrap().number(), want, "{text}");
        }
    }

    #[test]
    fn refuses_what_docker_refuses() {
        for text in [
            "", "0", "SIG", "SIGFOO", "RTMIN+16", "RTMIN+0", "RTMAX-15", "65", "-1", "RTMIN+ 1",
            "RTMIN++1",
        ] {
            let err = parse_signal(text).unwrap_err();
            assert_eq!(err.to_string(), format!("invalid signal: {text}"));
        }
    }

    #[test]
    fn every_number_prints_a_name_that_parses_back() {
        for n in 1..=64u8 {
            let signal = Signal(n);
            assert_eq!(parse_signal(&signal.name()).unwrap(), signal, "{n}");
        }
        assert_eq!(Signal::TERM.to_string(), "SIGTERM");
        assert_eq!(Signal(6).name(), "SIGABRT");
        assert_eq!(Signal(50).name(), "SIGRTMAX-14");
    }
}
