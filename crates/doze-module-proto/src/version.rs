//! Protocol versions (protocol.md row 1): a major both sides must share, and a minor each side knows up to. Within a
//! major, fields and calls are only ever added; a side uses a feature only when the agreed minor includes it.

use thiserror::Error;

/// The protocol this build speaks.
pub const CURRENT: Version = Version { major: 2, minor: 6 };

/// A protocol version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
}

/// Why two sides cannot talk.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("this side speaks protocol {ours_major}, the other speaks {theirs_major}: {advice}")]
pub struct Mismatch {
    pub ours_major: u16,
    pub theirs_major: u16,
    pub advice: &'static str,
}

/// The version both sides use: the shared major and the smaller minor.
pub fn negotiate(ours: Version, theirs: Version, ours_is_host: bool) -> Result<Version, Mismatch> {
    if ours.major != theirs.major {
        let host_newer = (ours.major > theirs.major) == ours_is_host;
        let advice = if host_newer {
            "update the module (doze modules upgrade)"
        } else {
            "update doze"
        };
        return Err(Mismatch {
            ours_major: ours.major,
            theirs_major: theirs.major,
            advice,
        });
    }
    Ok(Version {
        major: ours.major,
        minor: ours.minor.min(theirs.minor),
    })
}

/// A version names a release: whole numbers between dots, an optional `v` first (`0.2`, `v1.4.0`). `dev`, a commit or
/// an empty string is not one.
pub fn released(v: &str) -> bool {
    let v = v.strip_prefix('v').unwrap_or(v);
    !v.is_empty()
        && v.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The one order of doze and module versions: a leading `v` is ignored, dotted segments compare as numbers where both
/// are numbers and as text otherwise, and a missing segment counts as 0 (`0.3` is `0.3.0`; `0.10.0` is newer than
/// `0.9.1`).
pub fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    let (a, b) = (
        a.strip_prefix('v').unwrap_or(a),
        b.strip_prefix('v').unwrap_or(b),
    );
    let (mut x, mut y) = (a.split('.'), b.split('.'));
    loop {
        let (p, q) = match (x.next(), y.next()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (p, q) => (p.unwrap_or("0"), q.unwrap_or("0")),
        };
        let o = match (p.parse::<u64>(), q.parse::<u64>()) {
            (Ok(m), Ok(n)) => m.cmp(&n),
            _ => p.cmp(q),
        };
        if o.is_ne() {
            return o;
        }
    }
}

/// `a` is an older release than `b`; false unless both are releases (a development build is older than nothing, and
/// nothing is older than it).
pub fn older(a: &str, b: &str) -> bool {
    released(a) && released(b) && compare(a, b).is_lt()
}

/// Whether `latest` is a newer doze than `current`, as `doze update`, its daily line and the app's About all judge it:
/// both must be releases. A development build is never told a newer release is out (owner, 2026-12-13): it is not
/// a step on the release line, so About and `doze update` say "development build" and its commit instead.
pub fn newer(latest: &str, current: &str) -> bool {
    older(current, latest)
}

impl Version {
    /// Whether a feature introduced in minor `since` may be used under this agreed version.
    pub fn has(self, since: u16) -> bool {
        self.minor >= since
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_older_minor_wins_and_a_different_major_says_who_should_update() {
        let v = |major, minor| Version { major, minor };
        assert_eq!(negotiate(v(2, 3), v(2, 1), true), Ok(v(2, 1)));
        assert_eq!(negotiate(v(2, 0), v(2, 5), false), Ok(v(2, 0)));
        assert!(v(2, 1).has(1) && !v(2, 1).has(2));
        let host_newer = negotiate(v(3, 0), v(2, 4), true).unwrap_err();
        assert_eq!(
            host_newer.advice,
            "update the module (doze modules upgrade)"
        );
        let module_newer = negotiate(v(2, 0), v(3, 0), true).unwrap_err();
        assert_eq!(module_newer.advice, "update doze");
        // Seen from the module, the same mismatch gives the same advice.
        assert_eq!(
            negotiate(v(2, 4), v(3, 0), false).unwrap_err().advice,
            "update the module (doze modules upgrade)"
        );
    }
}

#[cfg(test)]
mod release_tests {
    use super::{compare, older, released};
    use std::cmp::Ordering::{Equal, Greater, Less};

    #[test]
    fn releases_order_by_number_and_a_missing_part_is_zero() {
        assert_eq!(compare("0.10.0", "0.9.9"), Greater);
        assert_eq!(compare("v1.2", "1.2.0"), Equal);
        assert_eq!(compare("2.0.0", "2.0.1"), Less);
        assert_eq!(
            compare("1.0.0-rc1", "1.0.0-rc2"),
            Less,
            "text where not a number"
        );
        assert!(
            released("v0.3.0")
                && released("0.2")
                && !released("dev")
                && !released("")
                && !released("1..2")
        );
        assert!(older("v0.2.9", "0.3") && !older("0.3", "0.3.0") && !older("0.4", "0.3"));
        assert!(
            !older("dev", "0.3.0") && !older("0.1.0", "dev"),
            "a dev build is never compared"
        );
    }

    /// The one "is a newer doze out" verdict, shared by `doze update`, its daily line and the app's About.
    #[test]
    fn a_newer_doze_is_a_later_release_and_a_dev_build_is_never_told_of_one() {
        use super::newer;
        assert!(newer("0.3.0", "0.2.1") && newer("v0.10", "0.9.9"));
        assert!(!newer("0.3.0", "v0.3") && !newer("0.2.0", "0.3.0"));
        assert!(
            !newer("0.3.0", "dev") && !newer("9.9.9", "preview") && !newer("0.3.0", ""),
            "a development build is never told"
        );
        assert!(
            !newer("dev", "0.3.0") && !newer("", "dev"),
            "only a release is newer"
        );
    }
}
