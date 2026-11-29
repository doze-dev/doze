//! Before the stack's apps start: while the system still says a name this daemon holds does not exist (a negative
//! answer it cached while the stack was down), the daemon says so and waits a bounded time for it to clear, so an app
//! that looks the name up at boot does not crash with ENOTFOUND (`doze_names::settle` has the rules). Nothing when
//! names are off or the system does not ask this registry's zone. Once a look has run its course (every name resolved,
//! or the budget spent and said once with the fix), not again for this daemon: a name the system never resolves (a VPN
//! or split DNS owning .doze, a stale /etc/resolver/doze) costs one wait, not one per `up`. A restart is a new
//! daemon, which is when a stale answer bites. Two `up`s at once wait on the same look.

use doze_names::Registry;
use std::sync::OnceLock;

/// The registry this daemon's names are in, once it serves them.
static SERVED: OnceLock<Registry> = OnceLock::new();
/// Whether a look has run its course for this daemon; held while one is in progress, so a second `up` waits for it
/// rather than going on early.
static SETTLED: tokio::sync::Mutex<bool> = tokio::sync::Mutex::const_new(false);

/// Called when the daemon serves its names (names on).
pub(crate) fn serving(reg: &Registry) {
    let _ = SERVED.set(reg.clone());
}

/// Waits (bounded) while the system refuses one of this daemon's names; logs what it waited for.
pub(crate) async fn settle(d: &crate::Daemon) {
    let Some(reg) = SERVED.get().cloned() else {
        return;
    };
    let mut settled = SETTLED.lock().await;
    if *settled {
        return;
    }
    let pid = i64::from(std::process::id());
    // Up to `BUDGET` on a blocking thread: one of the long jobs (`Daemon::heavy`), so follows keep their room.
    *settled = d.heavy(move || look(&reg, pid)).await.unwrap_or(false);
}

/// One look, and the wait: whether it ran its course (every name of `pid`'s resolved, or the budget was spent and
/// said). A machine whose system does not ask this zone, or a daemon with no names yet, has not: the next `up` looks
/// again (cheaply, with nothing to wait for).
fn look(reg: &Registry, pid: i64) -> bool {
    let hosts: Vec<String> = reg
        .snapshot()
        .into_iter()
        .filter(|(h, e)| e.pid == pid && !e.ip.is_empty() && doze_names::in_zone(h))
        .map(|(h, _)| h)
        .collect();
    #[allow(clippy::print_stderr)] // the daemon's stderr is its log file
    let log = |l: String| eprintln!("doze daemon: {l}");
    // The network daemon down while its job is installed (stopped, or exited): ask the helper to start it, cheaply
    // (its rate limit holds the asks down), before looking at the names it serves.
    let netd_down = Path::new(NETD_JOB).exists()
        && reg
            .path()
            .parent()
            .is_some_and(|h| !doze_names::listen::zone_usable(h, doze_names::Net::native()));
    if let Some(said) = kick_netd(netd_down, &|| doze_names::fixd_client::ask(Verb::KickNetd)) {
        log(said);
    }
    if hosts.is_empty() || !doze_names::settle::system_asks_here(reg) {
        return false;
    }
    let kicked = std::cell::Cell::new(None);
    let kicker = |refused: &[String]| {
        let (said, done) = kick(refused, &|| doze_names::fixd_client::ask(Verb::Reload))?;
        kicked.set(done.then(|| (refused.to_vec(), std::time::Instant::now())));
        Some(said)
    };
    // What is still refused after the budget was said in the log, with how to clear it; not waited for again.
    let left = doze_names::settle::wait_resolved(
        &hosts,
        (doze_names::settle::BUDGET, doze_names::settle::EVERY),
        &doze_names::settle::system_resolves,
        &kicker,
        &log,
    );
    if let Some(home) = reg.path().parent() {
        record(home, kicked.take(), &left);
    }
    true
}

use doze_names::fixd::Verb;
use doze_names::fixd_client::{Asked, INSTALL_HINT};
use std::path::Path;

/// The network daemon's launchd job, as setup installs it.
const NETD_JOB: &str = "/Library/LaunchDaemons/dev.doze.netd.plist";

/// When the network daemon is down (`down`) on macOS: asks the repair helper to start it; what to log. Nothing under
/// a test, off macOS, or when it is up.
fn kick_netd(down: bool, ask: &dyn Fn() -> Asked) -> Option<String> {
    if !down || !cfg!(target_os = "macos") || doze_os::guard::under_test() {
        return None;
    }
    kick_netd_said(&ask())
}

/// [`kick_netd`]'s words for how the ask ended.
fn kick_netd_said(asked: &Asked) -> Option<String> {
    Some(match asked {
        Asked::Done(r) => format!(
            "names: the network daemon was not running; doze's repair helper {}",
            r.said
        ),
        Asked::Refused(r) if asked.done_or_recent() => {
            format!(
                "names: the network daemon is not running; started moments ago ({})",
                r.said
            )
        }
        Asked::Refused(r) => format!(
            "names: the network daemon is not running; the repair helper did not start it: {}",
            r.said
        ),
        Asked::NotInstalled => format!("names: the network daemon is not running; {INSTALL_HINT}"),
        Asked::Failed(e) => format!(
            "names: the network daemon is not running; the repair helper could not be asked: {e}"
        ),
    })
}

/// What the daemon does when a name is refused while it settles (macOS): asks doze's repair helper to reload
/// mDNSResponder and flush the caches, at most as often as the helper allows; what to log, and whether it was done.
/// Nothing under a test (the helper changes the machine) or off macOS (there is no helper).
fn kick(refused: &[String], ask: &dyn Fn() -> Asked) -> Option<(String, bool)> {
    if !cfg!(target_os = "macos") || doze_os::guard::under_test() {
        return None;
    }
    kick_said(refused, &ask())
}

/// [`kick`]'s words for how the ask ended.
fn kick_said(refused: &[String], asked: &Asked) -> Option<(String, bool)> {
    let names = refused.join(", ");
    Some(match asked {
        Asked::Done(r) => (format!("doze's repair helper {} for {names}", r.said), true),
        Asked::Refused(r) if asked.done_or_recent() => (
            format!(
                "doze's repair helper reloaded moments ago ({}); waiting for {names}",
                r.said
            ),
            false,
        ),
        Asked::Refused(r) => (
            format!("doze's repair helper did not reload: {}", r.said),
            false,
        ),
        Asked::NotInstalled => (
            format!("no repair helper here to clear it: {INSTALL_HINT}"),
            false,
        ),
        Asked::Failed(e) => (
            format!("doze's repair helper could not be asked: {e}"),
            false,
        ),
    })
}

/// A reload that cleared the refusal is recorded as a repair (`doze doctor` shows it); one that did not, is not.
fn record(
    home: &std::path::Path,
    kicked: Option<(Vec<String>, std::time::Instant)>,
    left: &[String],
) {
    let Some((refused, at)) = kicked else { return };
    let cleared: Vec<&String> = refused.iter().filter(|h| !left.contains(h)).collect();
    if cleared.is_empty() {
        return;
    }
    let names: Vec<&str> = cleared.iter().map(|s| s.as_str()).collect();
    let _ = doze_names::fixed::record(
        home,
        doze_names::fixed::Fixed::now(
            format!(
                "the system refused {} while the stack came up",
                names.join(", ")
            ),
            "fixd reload: HUP mDNSResponder, flush the caches",
            format!(
                "resolved {:.1}s after the reload",
                at.elapsed().as_secs_f32()
            ),
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use doze_names::fixd::Reply;

    fn reply(ok: bool, refused: Option<&str>) -> Reply {
        Reply {
            ok,
            verb: Some("reload".into()),
            said: "said".into(),
            refused: refused.map(str::to_owned),
            retry_ms: None,
        }
    }

    #[test]
    fn a_stopped_network_daemon_is_started_through_the_helper_and_each_answer_said() {
        let asked = std::cell::Cell::new(0);
        let ask = || {
            asked.set(asked.get() + 1);
            Asked::NotInstalled
        };
        assert!(kick_netd(false, &ask).is_none() && kick_netd(true, &ask).is_none());
        assert_eq!(asked.get(), 0, "up, or under a test: never asked");
        let cases = [
            (Asked::Done(reply(true, None)), "repair helper said"),
            (
                Asked::Refused(reply(false, Some("rate"))),
                "started moments ago",
            ),
            (
                Asked::Refused(reply(false, Some("peer"))),
                "did not start it: said",
            ),
            (Asked::NotInstalled, "doze doctor --fix"),
            (Asked::Failed("boom".into()), "could not be asked: boom"),
        ];
        for (a, want) in cases {
            let said = kick_netd_said(&a).unwrap();
            assert!(
                said.contains(want) && said.contains("network daemon"),
                "{a:?}: {said}"
            );
        }
    }

    #[test]
    fn under_a_test_the_helper_is_never_asked() {
        let asked = std::cell::Cell::new(false);
        let got = kick(&["api.shop.doze".into()], &|| {
            asked.set(true);
            Asked::NotInstalled
        });
        assert!(got.is_none() && !asked.get());
    }

    #[test]
    fn each_way_an_ask_ends_is_said_and_only_a_reload_counts() {
        let names = ["api.shop.doze".to_string()];
        let cases = [
            (
                Asked::Done(reply(true, None)),
                "doze's repair helper said for api.shop.doze",
                true,
            ),
            (
                Asked::Refused(reply(false, Some("rate"))),
                "reloaded moments ago",
                false,
            ),
            (
                Asked::Refused(reply(false, Some("peer"))),
                "did not reload: said",
                false,
            ),
            (Asked::NotInstalled, "doze doctor --fix", false),
            (
                Asked::Failed("boom".into()),
                "could not be asked: boom",
                false,
            ),
        ];
        for (asked, want, done) in cases {
            let (said, d) = kick_said(&names, &asked).unwrap();
            assert!(said.contains(want), "{asked:?}: {said}");
            assert_eq!(d, done, "{asked:?}");
        }
    }

    #[test]
    fn a_reload_is_recorded_only_when_it_cleared_a_name() {
        let home = std::env::temp_dir().join(format!("dz-daemon-fixed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let refused = vec!["api.shop.doze".to_string()];
        record(&home, None, &[]);
        record(
            &home,
            Some((refused.clone(), std::time::Instant::now())),
            &refused,
        );
        assert!(
            doze_names::fixed::recent(&home).is_empty(),
            "nothing cleared, nothing fixed"
        );
        record(&home, Some((refused, std::time::Instant::now())), &[]);
        let all = doze_names::fixed::recent(&home);
        assert_eq!(all.len(), 1);
        assert!(
            all[0].what.contains("api.shop.doze") && all[0].how.starts_with("fixd reload"),
            "{all:?}"
        );
        let _ = std::fs::remove_dir_all(&home);
    }
}
