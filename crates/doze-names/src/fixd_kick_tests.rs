use super::*;

const KICKSTART: &str = "/bin/launchctl kickstart system/dev.doze.netd";

fn kick(m: &dyn Machine, keep: &Mem, mem: &mut Memory, at_s: u64) -> Reply {
    handle(
        &Verb::KickNetd.request().into_bytes(),
        PEER,
        &cfg(),
        (m, keep),
        mem,
        at(at_s),
    )
}

/// Every way `launchctl kickstart` can end, as fixd sees it within [`KICK_WAIT`], and fixd's answer to each: done,
/// failed (with launchctl's words), or done with launchd left to start netd at its throttle. Always one kickstart, and
/// always counted against the limit.
#[test]
fn kick_netd_state_table() {
    let failed =
        "/bin/launchctl kickstart system/dev.doze.netd: exit status: 113 Could not find service";
    let rows: [(&str, Waited, Result<&str, &str>); 3] = [
        (
            "returns at once, ok",
            Waited::Exited(Ok(())),
            Ok(Verb::KickNetd.says()),
        ),
        (
            "returns at once, an error",
            Waited::Exited(Err(failed.into())),
            Err(failed),
        ),
        // Late (the throttle runs out after the bound) and never (stuck) are the same to the answer: still running at
        // the bound. What happens to the program after is Running's, tested with real programs below.
        (
            "still running at the bound (late, or never)",
            Waited::Late,
            Ok(KICK_HELD),
        ),
    ];
    for (name, within, want) in rows {
        let m = Fake {
            within: Some(within),
            ..Fake::default()
        };
        let keep = Mem::default();
        let r = kick(&m, &keep, &mut Memory::default(), 0);
        assert_eq!(*m.ran.borrow(), [KICKSTART], "{name}");
        match want {
            Ok(said) => {
                assert!(r.ok && r.refused.is_none(), "{name}: {r:?}");
                assert_eq!(r.said, said, "{name}");
            }
            Err(said) => {
                assert_eq!(r.refused.as_deref(), Some("failed"), "{name}: {r:?}");
                assert_eq!(r.said, said, "{name}");
            }
        }
        assert_eq!(r.verb.as_deref(), Some("kick-netd"), "{name}");
        assert!(
            keep.state.borrow().starts_with("kick-netd "),
            "{name}: counted: {:?}",
            keep.state.borrow()
        );
        assert_eq!(keep.log.borrow().len(), 1, "{name}: one audit line");
    }
    // The held answer reads as what the helper did, after "doze's repair helper" (the daemon's and doctor's lines).
    assert!(KICK_HELD.starts_with("asked launchd") && KICK_HELD.contains("within 10 s"));
    assert!(KICK_WAIT <= Duration::from_secs(1) && KICK_WAIT < crate::fixd_client::TIMEOUT / 2);
}

/// Two kicks inside netd's throttle, whatever the first's kickstart did: the second runs nothing and is the rate
/// limit's answer at once, which the asker takes as done moments ago; after the 10 s gap a kick runs again.
#[test]
fn two_kicks_inside_the_throttle_run_one_kickstart() {
    for first in [Waited::Exited(Ok(())), Waited::Late] {
        let m = Fake {
            within: Some(first.clone()),
            ..Fake::default()
        };
        let (keep, mut mem) = (Mem::default(), Memory::default());
        assert!(kick(&m, &keep, &mut mem, 0).ok, "{first:?}");
        let again = kick(&m, &keep, &mut mem, 3);
        assert_eq!(
            again.refused.as_deref(),
            Some("rate"),
            "{first:?}: {again:?}"
        );
        assert_eq!(again.retry_ms, Some(7000));
        assert!(crate::fixd_client::Asked::Refused(again).done_or_recent());
        // A fixd started afresh (its memory gone) still has the file's word for it.
        let fresh = kick(&m, &keep, &mut Memory::default(), 9);
        assert_eq!(
            fresh.refused.as_deref(),
            Some("rate"),
            "{first:?}: {fresh:?}"
        );
        assert_eq!(*m.ran.borrow(), [KICKSTART], "{first:?}: one kickstart");
        assert!(kick(&m, &keep, &mut mem, 10).ok);
        assert_eq!(m.ran.borrow().len(), 2, "{first:?}");
    }
}

/// Real programs standing in for `launchctl kickstart`, run the way fixd runs it (bounded, polled, reaped).
#[cfg(unix)]
#[path = "fixd_kick_real_tests.rs"]
mod real;
