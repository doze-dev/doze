//! The repairs `doze doctor` makes on its own, with no password ([`doze_doctor::unasked`]), asked through this CLI's
//! host, and those made lately, for doctor's report. `--look` makes none of them.

use crate::ctx::Ctx;
use doze_doctor::{Check, Machine, State, unasked};
use doze_names::fixed::recent;
use std::path::Path;

/// Makes the safe repairs this machine needs; a check line for each one tried.
pub(crate) fn safe(ctx: &Ctx<'_>, m: &Machine) -> Vec<Check> {
    unasked::safe(m, &|verb| ctx.host.fixd(verb), ctx.host.settle())
}

/// How long a repair stays in doctor's report.
const LATELY: u64 = 24 * 3600;

/// The repairs recorded in the last day (by doctor, doze trust or a stack's daemon), newest first, but the newest
/// `skip` (this run's, said already): `fixed: …` lines.
pub(crate) fn fixed_lately(home: &Path, now: u64, skip: usize) -> Vec<Check> {
    let mut all = recent(home);
    all.reverse();
    all.into_iter()
        .skip(skip)
        .filter(|f| now.saturating_sub(f.when) < LATELY)
        .map(|f| {
            Check::new(
                "fixed",
                State::Ok,
                format!(
                    "{} ago: {} · {} · {}",
                    ago(now.saturating_sub(f.when)),
                    f.what,
                    f.how,
                    f.evidence
                ),
            )
        })
        .collect()
}

fn ago(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m", secs / 60),
        _ => format!("{}h", secs / 3600),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use doze_names::fixed::{Fixed, record};

    #[test]
    fn recent_repairs_are_shown_for_a_day_newest_first() {
        let home = std::env::temp_dir().join(format!("dz-cli-fixed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let mut old = Fixed::now("old", "how", "evidence");
        old.when -= 2 * LATELY;
        record(&home, old).unwrap();
        record(&home, Fixed::now("first", "how", "evidence")).unwrap();
        record(&home, Fixed::now("second", "fixd reload", "listed")).unwrap();
        let now = Fixed::now("", "", "").when + 90;
        assert_eq!(
            fixed_lately(&home, now, 1).len(),
            1,
            "this run's own are not said twice"
        );
        let shown = fixed_lately(&home, now, 0);
        assert_eq!(shown.len(), 2, "{shown:?}");
        assert!(
            shown[0]
                .detail
                .starts_with("1m ago: second · fixd reload · listed"),
            "{shown:?}"
        );
        assert!(shown[1].detail.contains("first"));
        assert!(
            shown
                .iter()
                .all(|c| c.name == "fixed" && c.state == State::Ok)
        );
        assert_eq!(ago(5), "5s");
        assert_eq!(ago(7200), "2h");
        let _ = std::fs::remove_dir_all(&home);
    }
}
