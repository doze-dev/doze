//! What doze repaired on its own: `<home>/fixed.json`, the last [`KEEP`] repairs, each with when, what, how and the
//! evidence it worked. Every surface that repairs without asking (doze trust's check after its run, doctor, the stack's
//! daemon while it settles) adds a line, and `doze doctor` shows them, so a repair is never silent.

use crate::Error;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The file under the doze home.
pub const FILE: &str = "fixed.json";
/// How many repairs are kept.
pub const KEEP: usize = 10;

/// One repair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fixed {
    /// Seconds since 1970.
    pub when: u64,
    /// What was wrong ("macOS had not taken up the route for dev.acme.com").
    pub what: String,
    /// How it was repaired ("fixd reload: HUP mDNSResponder, flush the caches").
    pub how: String,
    /// What shows it worked ("scutil --dns listed it 0.4 s later").
    pub evidence: String,
}

impl Fixed {
    /// A repair made now.
    pub fn now(
        what: impl Into<String>,
        how: impl Into<String>,
        evidence: impl Into<String>,
    ) -> Fixed {
        Fixed {
            when: SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            what: what.into(),
            how: how.into(),
            evidence: evidence.into(),
        }
    }
}

/// The record's path under `home`.
pub fn path(home: &Path) -> PathBuf {
    home.join(FILE)
}

/// The repairs recorded under `home`, oldest first; none when there is no record or it cannot be read.
pub fn recent(home: &Path) -> Vec<Fixed> {
    std::fs::read(path(home))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Adds a repair to the record under `home`, keeping the last [`KEEP`].
pub fn record(home: &Path, f: Fixed) -> Result<(), Error> {
    let mut all = recent(home);
    all.push(f);
    let drop = all.len().saturating_sub(KEEP);
    all.drain(..drop);
    let text = serde_json::to_vec_pretty(&all).map_err(|e| Error::Io(std::io::Error::other(e)))?;
    doze_os::fs::create_private(home)?;
    crate::write_atomic::write_atomic(&path(home), &text, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_keeps_the_last_ten_in_order() {
        let home = std::env::temp_dir().join(format!("dz-fixed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        assert!(recent(&home).is_empty());
        for i in 0..13 {
            record(&home, Fixed::now(format!("what {i}"), "how", "evidence")).unwrap();
        }
        let all = recent(&home);
        assert_eq!(all.len(), KEEP);
        assert_eq!(all.first().unwrap().what, "what 3");
        assert_eq!(all.last().unwrap().what, "what 12");
        std::fs::write(path(&home), "not json").unwrap();
        assert!(
            recent(&home).is_empty(),
            "an unreadable record reads as none"
        );
        record(&home, Fixed::now("again", "how", "evidence")).unwrap();
        assert_eq!(recent(&home).len(), 1);
        let _ = std::fs::remove_dir_all(&home);
    }
}
