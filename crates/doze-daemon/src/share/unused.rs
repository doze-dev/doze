//! The daemon of the shared containers ends by itself when nobody has used them for a while: no project is connected, no
//! client is, and none is awake. The next project that needs one starts it again, and the record says all it had.
//!
//! It decides under the lock that lets connections and asks in ([`crate::door`]), as `share.stop` does: one that comes at
//! that moment is served whole and the time begins again, or is told that the daemon ends (`leaving`) and asks the next.

use super::Shares;
use crate::Daemon;
use doze_engine::state::State;
use std::time::Instant;

/// Comes back once the door is shut because nobody used the containers for [`Limits::unused`](super::Limits); never in a
/// daemon that has none.
pub(super) async fn unused(d: &Daemon) {
    let Some(shares) = &d.inner.shares else {
        return std::future::pending().await;
    };
    let limit = shares.0.limits.unused;
    let mut changes = d.engine().changes();
    let mut moves = shares.0.moves.subscribe();
    let mut since = None;
    loop {
        changes.mark_unchanged();
        // From now, unless it was so before.
        since = since
            .or_else(|| Some(Instant::now()))
            .filter(|_| nobody(d, shares));
        let left = since.map(|s| limit.saturating_sub(s.elapsed()));
        if left.is_some_and(|l| l.is_zero()) {
            if d.inner.door.shut_if_empty(|| nobody(d, shares)) {
                crate::say::say(format_args!(
                    "nobody used the shared containers for {} s",
                    limit.as_secs()
                ));
                return;
            }
            since = None;
            continue;
        }
        let passes = async {
            match left {
                Some(left) => tokio::time::sleep(left).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = passes => {}
            _ = changes.changed() => {}
            // A project asked, came or answered, which may be over again already.
            _ = moves.changed() => since = None,
        }
    }
}

fn nobody(d: &Daemon, shares: &Shares) -> bool {
    let rests =
        |i: &doze_engine::Instance| matches!(i.state, State::Reaped | State::Failed | State::Done);
    shares.0.connected.borrow().is_empty()
        && d.engine()
            .snapshot()
            .iter()
            .all(|i| rests(i) && i.conns == 0)
}

#[cfg(all(test, unix))]
#[path = "unused_tests.rs"]
mod tests;
