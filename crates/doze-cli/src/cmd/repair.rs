//! The repairs `doze doctor` makes on its own, with no password (owner decision 2026-11-28): only what doze's repair
//! helper does (`doze_names::fixd`), only on macOS, and only on a machine whose setup is this build's. A missing zone
//! route (/etc/resolver/doze) is written again; a network daemon that is not running is started. Each is checked
//! again after, and only a repair the check confirms is recorded (`doze_names::fixed`) and said as `fixed: …`. One the
//! check does not confirm is said as tried, beside the check that still fails. `--look` makes none of them.

use crate::ctx::Ctx;
use doze_doctor::{Check, Machine, State};
use doze_names::fixd::Verb;
use doze_names::fixd_client::{Asked, INSTALL_HINT};
use doze_names::fixed::{Fixed, recent, record};
use std::path::Path;
use std::time::{Duration, Instant};

/// How a repair is told to have worked: the setup check's step that must now be done.
struct Repair {
    verb: Verb,
    /// The setup step ("resolver route", "network").
    step: &'static str,
    what: &'static str,
}

const REPAIRS: [Repair; 2] = [
    Repair {
        verb: Verb::ZoneRoute,
        step: "resolver route",
        what: "the zone's route /etc/resolver/doze was missing",
    },
    Repair {
        verb: Verb::KickNetd,
        step: "network",
        what: "the doze network daemon was not running",
    },
];

/// Makes the safe repairs this machine needs; a check line for each one tried (`fixed: …` when the check after it
/// passed), and one line when there is no repair helper to make them.
pub(crate) fn safe(ctx: &Ctx<'_>, m: &Machine) -> Vec<Check> {
    if m.zone_off || !m.setup.netd_job_current() {
        // Never set up, or set up by an older doze: that is setup's to do (doze doctor --fix), not a repair.
        return Vec::new();
    }
    let done = |step: &str| {
        m.setup
            .check()
            .steps
            .iter()
            .find(|s| s.name == step)
            .is_some_and(|s| s.done)
    };
    let mut out = Vec::new();
    // A helper installed for another zone resolver port (DOZE_ZONE_RESOLVER changed since setup) writes its own
    // port: the route would be rewritten, and called missing again, every run. Said once, as setup's to fix.
    let zone_port = doze_names::resolver_addr()
        .rsplit_once(':')
        .and_then(|(_, p)| p.parse::<u16>().ok());
    let mismatch = m.setup.fixd_port().filter(|p| Some(*p) != zone_port);
    if let Some(p) = mismatch {
        out.push(Check::new(
            "repair helper",
            State::Warn,
            format!(
                "installed for the zone resolver on port {p}, and this zone's is on {}: run doze dns-setup (one \
                 password) to install it for this one; until then doctor does not rewrite /etc/resolver/doze",
                zone_port.map_or_else(|| "?".into(), |z| z.to_string())
            ),
        ));
    }
    for r in REPAIRS
        .iter()
        .filter(|r| !done(r.step) && !(mismatch.is_some() && r.verb == Verb::ZoneRoute))
    {
        let asked = ctx.host.fixd(r.verb);
        let start = Instant::now();
        match &asked {
            Asked::NotInstalled => {
                out.push(Check::new(
                    "repair helper",
                    State::Warn,
                    format!(
                        "not installed, so {} was not repaired: {INSTALL_HINT}",
                        r.what
                    ),
                ));
                // No helper for one is no helper for any.
                break;
            }
            Asked::Done(reply) => out.push(confirmed(ctx, m, r, &reply.said, start, &done)),
            Asked::Refused(reply) => out.push(Check::new(
                format!("repair: {}", r.step),
                State::Warn,
                format!(
                    "doze's repair helper did not {}: {}",
                    r.verb.word(),
                    reply.said
                ),
            )),
            Asked::Failed(e) => out.push(Check::new(
                format!("repair: {}", r.step),
                State::Warn,
                format!("doze's repair helper could not be asked: {e}"),
            )),
        }
    }
    out
}

/// After the helper said it did `r`: whether the setup check now passes (waited for, a beat), recorded and said as
/// `fixed: …` when it does, said as tried when it does not.
fn confirmed(
    ctx: &Ctx<'_>,
    m: &Machine,
    r: &Repair,
    said: &str,
    start: Instant,
    done: &dyn Fn(&str) -> bool,
) -> Check {
    // launchd starts the daemon a beat after the kickstart returns; a route is read at once.
    let ok = settled(ctx.host.settle(), || done(r.step));
    if ok {
        let f = Fixed::now(
            r.what,
            format!("fixd {}: {}", r.verb.word(), said),
            format!(
                "doze doctor's check of {} passed {:.1}s later",
                r.step,
                start.elapsed().as_secs_f32()
            ),
        );
        let note = record(m.home(), f.clone())
            .err()
            .map(|e| format!(" (not recorded: {e})"))
            .unwrap_or_default();
        Check::new(
            format!("fixed: {}", r.step),
            State::Ok,
            format!("{} · {} · {}{note}", f.what, f.how, f.evidence),
        )
    } else {
        Check::new(
            format!("repair: {}", r.step),
            State::Warn,
            format!(
                "doze's repair helper {}, and the check still fails (see the check above)",
                said
            ),
        )
    }
}

/// Waits up to `budget` for `ok`; whether it came.
fn settled(budget: Duration, ok: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if ok() {
            return true;
        }
        if start.elapsed() >= budget {
            return false;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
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

    #[test]
    fn a_check_that_comes_is_waited_for_and_one_that_does_not_is_given_up() {
        let n = std::cell::Cell::new(0);
        assert!(settled(Duration::from_secs(5), || {
            n.set(n.get() + 1);
            n.get() >= 2
        }));
        assert!(!settled(Duration::ZERO, || false));
    }
}
