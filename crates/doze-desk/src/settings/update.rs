//! Settings › About's update line: whether a newer doze is out. It says what doze's one update check last found: the
//! registry's signed release file, read by `doze __refresh --latest` (the check behind `doze update` and its daily
//! line) and kept in `<home>/update.json` (doze-cli `update::State`). The newest is judged by doze's one comparator,
//! `doze_module_proto::version::newer`, so About and the CLI never disagree. The app reads the file when About opens
//! and again when it changes; Check now runs the check. Nothing here touches the network.

use std::time::SystemTime;

use serde::Serialize;

use crate::page::time::Zone;
use doze_module_proto::version;

/// What About says of doze's own version (Go `view.Update`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Update {
    pub current: String,
    /// A development build: never told a newer release is out. About says "development build"
    /// and its commit instead, and has nothing to check.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dev: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub latest: String,
    /// "10 Nov 2026". The release file carries no date: empty unless a fixture says one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub published: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub newer: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// "15:04".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub checked: String,
}

/// What the update check last found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The newest release it read, if it read one.
    pub latest: Option<String>,
    /// When it read it.
    pub checked: Option<SystemTime>,
    /// Why the last check read nothing, when it ran and could not.
    pub failed: Option<String>,
}

/// What About says, given this doze's version, what the check found, and where releases are published
/// (`https://github.com/doze-dev/doze/releases`: What's new opens the release's page there). A development build
/// is told nothing the check found.
pub fn update_of(current: &str, found: &Found, releases: &str, zone: Zone) -> Update {
    let mut u = Update {
        current: current.trim_start_matches('v').to_owned(),
        ..Update::default()
    };
    if !version::released(current) {
        u.dev = true;
        return u;
    }
    u.error = found.failed.clone().unwrap_or_default();
    if let Some(latest) = &found.latest {
        u.latest = latest.trim_start_matches('v').to_owned();
        u.url = format!("{releases}/tag/v{}", u.latest);
        u.newer = version::newer(latest, current);
    }
    if let Some(t) = found.checked {
        let hm = zone.clock(t);
        u.checked = hm.get(..5).unwrap_or(&hm).to_owned();
    }
    u
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    const RELEASES: &str = "https://github.com/doze-dev/doze/releases";

    fn found(latest: &str) -> Found {
        Found {
            latest: Some(latest.into()),
            // 2026-11-13T09:05:00Z.
            checked: Some(UNIX_EPOCH + Duration::from_secs(1_794_560_700)),
            failed: None,
        }
    }

    #[test]
    fn says_when_a_newer_doze_is_out() {
        let u = update_of("0.2.1", &found("0.3.0"), RELEASES, Zone::UTC);
        assert!(u.newer && u.latest == "0.3.0");
        assert_eq!(u.url, format!("{RELEASES}/tag/v0.3.0"));
        assert_eq!(u.checked, "09:05");
        assert!(!update_of("0.3.0", &found("0.3.0"), RELEASES, Zone::UTC).newer);
        assert!(!update_of("v0.3", &found("0.3.0"), RELEASES, Zone::UTC).newer);
    }

    /// The version table: this doze, the newest release the check read, and what About says. The CLI's line and
    /// `doze update` judge by the same `newer`, so they agree row for row; a development build is never told of a
    /// release, whatever the check read.
    #[test]
    fn the_version_table_and_a_development_build_is_never_told_of_a_release() {
        // (current, latest, newer, dev, latest shown)
        let rows = [
            ("0.2.1", "0.3.0", true, false, "0.3.0"),
            ("v0.2.1", "v0.10.0", true, false, "0.10.0"),
            ("0.3.0", "0.3.0", false, false, "0.3.0"),
            ("0.3", "0.3.0", false, false, "0.3.0"),
            ("0.4.0", "0.3.0", false, false, "0.3.0"),
            // A beta is offered the next one and the final release; a final release is never offered a beta.
            ("0.4.0-beta.1", "0.4.0-beta.2", true, false, "0.4.0-beta.2"),
            (
                "0.4.0-beta.9",
                "0.4.0-beta.10",
                true,
                false,
                "0.4.0-beta.10",
            ),
            ("0.4.0-beta.2", "0.4.0", true, false, "0.4.0"),
            ("0.4.0-beta.2", "0.3.0", false, false, "0.3.0"),
            ("0.3.0", "0.4.0-beta.1", false, false, "0.4.0-beta.1"),
            ("0.4.0", "0.4.0-beta.1", false, false, "0.4.0-beta.1"),
            ("dev", "0.3.0", false, true, ""),
            ("dev", "9.9.9", false, true, ""),
            ("", "0.3.0", false, true, ""),
        ];
        for (current, latest, newer, dev, shown) in rows {
            let u = update_of(current, &found(latest), RELEASES, Zone::UTC);
            assert_eq!(
                (u.newer, u.dev, u.latest.as_str()),
                (newer, dev, shown),
                "{current} vs {latest}"
            );
            assert_eq!(
                u.newer,
                version::newer(latest, current),
                "{current} vs {latest}"
            );
        }
        let failed = Found {
            failed: Some("the registry can't be reached".into()),
            ..found("0.3.0")
        };
        let dev = update_of("dev", &failed, RELEASES, Zone::UTC);
        assert!(dev.error.is_empty() && dev.checked.is_empty() && dev.url.is_empty());
    }

    #[test]
    fn a_check_that_read_nothing_says_why_and_no_check_says_nothing() {
        let failed = Found {
            failed: Some("the registry publishes no release file yet".into()),
            ..Found::default()
        };
        let u = update_of("0.2.1", &failed, RELEASES, Zone::UTC);
        assert!(!u.newer && u.latest.is_empty());
        assert_eq!(u.error, "the registry publishes no release file yet");
        let none = update_of("0.2.1", &Found::default(), RELEASES, Zone::UTC);
        assert!(none.error.is_empty() && none.checked.is_empty());
    }
}
