//! The note that the engine was uninstalled on purpose, as every front door reads it: `doze containers uninstall` or
//! `dzc uninstall` writes it into the engine's install record (`<home>/containers/engine/state.json`, field
//! `uninstalled`), and `install` (or the app's Set up) clears it. While it stands nothing puts the engine back by
//! itself: the app's start, `dzc`'s first run and a stack's `container` block each say it is uninstalled instead.
//!
//! The record is written by doze-containers-cli (`engine_set::State`); this is its one reader for programs that do
//! not link the CLI (the stack daemon, the app's hub). A record that cannot be read is no note.

use std::path::{Path, PathBuf};

/// The most the record may be.
const LIMIT: u64 = 1 << 20;

/// Who uninstalled the engine, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uninstalled {
    /// When, in milliseconds since the epoch.
    pub at_ms: u64,
    /// The front door it was uninstalled through: `doze` or `dzc`.
    pub by: String,
}

impl Uninstalled {
    /// The day it was uninstalled, as `2026-12-11` (UTC).
    #[must_use]
    pub fn day(&self) -> String {
        day(self.at_ms)
    }

    /// The sentence every surface starts from: `the containers engine is uninstalled (removed on 2026-12-11)`.
    #[must_use]
    pub fn said(&self) -> String {
        format!(
            "the containers engine is uninstalled (removed on {})",
            self.day()
        )
    }
}

/// The engine's install record under Doze's home `home`.
#[must_use]
pub fn record(home: &Path) -> PathBuf {
    home.join("containers").join("engine").join("state.json")
}

/// The note under `home`, if the engine was uninstalled on purpose and not installed since.
#[must_use]
pub fn read(home: &Path) -> Option<Uninstalled> {
    let path = record(home);
    if std::fs::metadata(&path).ok()?.len() > LIMIT {
        return None;
    }
    let text = std::fs::read(&path).ok()?;
    parse(&text)
}

/// The note in a record's bytes.
#[must_use]
pub fn parse(record: &[u8]) -> Option<Uninstalled> {
    let v: serde_json::Value = serde_json::from_slice(record).ok()?;
    let note = v.get("uninstalled")?;
    Some(Uninstalled {
        at_ms: note.get("at_ms")?.as_u64()?,
        by: note.get("by")?.as_str()?.to_owned(),
    })
}

/// Milliseconds since the epoch as a UTC date (Howard Hinnant's `civil_from_days`, for dates from 1970 on).
#[must_use]
pub fn day(ms: u64) -> String {
    let days = ms / 1000 / 86_400;
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_note_is_read_from_the_record_and_nothing_else_is_one() {
        let rec = br#"{"in_use":null,"uninstalled":{"at_ms":1796947200000,"by":"dzc"}}"#;
        let note = parse(rec).unwrap();
        assert_eq!(note.by, "dzc");
        assert_eq!(note.day(), "2026-12-11");
        assert_eq!(
            note.said(),
            "the containers engine is uninstalled (removed on 2026-12-11)"
        );
        assert_eq!(parse(br#"{"in_use":"0.3.0-abc"}"#), None);
        assert_eq!(parse(br#"{"uninstalled":{"by":"doze"}}"#), None);
        assert_eq!(parse(b"not json"), None);
        assert_eq!(read(Path::new("/nonexistent/doze-home")), None);
    }

    #[test]
    fn days_from_the_epoch() {
        assert_eq!(day(0), "1970-01-01");
        assert_eq!(day(951_782_400_000), "2000-02-29");
        assert_eq!(day(1_796_947_199_999), "2026-12-10");
    }
}
