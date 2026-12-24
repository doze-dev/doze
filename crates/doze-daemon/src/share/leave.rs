//! `share.stop`: a newer doze asks this daemon to end, so its own runs the shared containers. The daemon decides alone,
//! under the lock that lets connections in ([`crate::door`]): a count read by somebody else could be old by the time they
//! act on it. Of two dozes only the newer is heard, or two installed versions would replace each other for ever.

use crate::Daemon;
use crate::unary::failed;
use doze_control::skew::replaces;
use doze_control::{Build, Response, fault};
use std::time::Duration;

/// What a request is told that came after the door was shut.
pub(crate) const LEAVING: &str =
    "the daemon of the shared containers is about to end; asked again, the next one answers";

/// Between the yes and the end: the answer is still written to whoever asked.
const LAST_WORDS: Duration = Duration::from_millis(250);

pub(crate) fn stop(d: &Daemon, asks: Option<&Build>) -> Response {
    let own = &d.inner.info.build;
    if d.inner.host.is_none() {
        return failed(
            "only the daemon of the shared containers ends this way",
            fault::USAGE,
        );
    }
    let Some(asks) = asks else {
        return failed("share.stop needs to be told who asks (build)", fault::USAGE);
    };
    if !replaces(asks, own) {
        let why = format!(
            "the shared containers are run by doze {}, and {} is not newer",
            own.version, asks.version
        );
        return failed(&why, fault::NOT_NEWER);
    }
    let clients = || -> u32 { d.engine().snapshot().iter().map(|i| i.conns).sum() };
    if d.inner.door.shut_if_empty(|| clients() == 0) {
        crate::say::say(format_args!("doze {} takes over", asks.version));
        return Response {
            ok: true,
            ..Response::default()
        };
    }
    let using = match clients() {
        0 => "work is under way in them".to_owned(),
        1 => "1 connection is open".to_owned(),
        n => format!("{n} connections are open"),
    };
    failed(
        &format!("the shared containers are in use: {using}"),
        fault::IN_USE,
    )
}

impl Daemon {
    /// Comes back when this daemon is to end because a newer doze takes its place, or nobody uses what it runs.
    pub(crate) async fn left(&self) {
        tokio::select! {
            () = self.inner.door.shut() => {}
            () = super::unused::unused(self) => {}
        }
        tokio::time::sleep(LAST_WORDS).await;
    }
}

#[cfg(test)]
#[path = "leave_tests.rs"]
mod tests;
