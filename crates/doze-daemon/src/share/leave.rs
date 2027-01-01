//! `share.stop`: a newer doze asks this daemon to end, so its own runs the shared containers. The daemon decides alone,
//! under the lock that lets connections in ([`crate::door`]): a count read by somebody else could be old by the time they
//! act on it. A first start that is not finished is use, too: this daemon's stop would cut it. Of two dozes only the newer is heard, or two installed versions would replace each other for ever.

use crate::Daemon;
use crate::unary::failed;
use doze_control::skew::replaces;
use doze_control::{Build, Response, fault};
use std::time::Duration;

/// What a request is told that came after the door was shut.
pub(crate) const LEAVING: &str =
    "the daemon of the shared containers is about to end; asked again, the next one answers";

/// The same of this daemon, whichever it is.
pub(crate) fn leaving(d: &Daemon) -> &'static str {
    match d.inner.host.is_some() {
        true => LEAVING,
        false => {
            "doze up is starting the project's daemon again; asked again, the next one answers"
        }
    }
}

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
    let all = d.inner.containers.now();
    let first = || all.iter().find(|c| !c.first_start_word().is_empty());
    if d.inner
        .door
        .shut_if_empty(|| clients() == 0 && first().is_none())
    {
        crate::say::say(format_args!("doze {} takes over", asks.version));
        return Response {
            ok: true,
            ..Response::default()
        };
    }
    let using = match clients() {
        0 if let Some(c) = first() => {
            format!("{} has not finished its first start", c.want().block)
        }
        0 => "work is under way in them".to_owned(),
        1 => "1 connection is open".to_owned(),
        n => format!("{n} connections are open"),
    };
    failed(
        &format!("the shared containers are in use: {using}"),
        fault::IN_USE,
    )
}

/// How long, after everything stopped, what was asked before the stop is waited for: its wakes and starts have failed by
/// then.
const ANSWERS: Duration = Duration::from_secs(5);

impl Daemon {
    /// This daemon stops, whatever for. From now on what is asked of the one of the shared containers does nothing, and is
    /// told so, and no client gets in; any other daemon goes on as it is.
    pub(crate) fn closes(&self) {
        if self.inner.host.is_some() {
            self.inner.door.close();
        }
    }

    /// Everything has stopped. Whoever still asks the daemon of the shared containers is answered, and told on every
    /// connection that it leaves, before it is gone: what then has no answer was never begun.
    pub(crate) async fn last_words(&self) {
        if self.inner.host.is_some() {
            self.inner.leaves.send_replace(true);
            let _ = tokio::time::timeout(ANSWERS, self.inner.leaves.closed()).await;
        }
    }

    /// Comes back when this daemon is to end because a newer doze takes its place, or nobody uses what it runs.
    pub(crate) async fn left(&self) {
        tokio::select! {
            () = self.inner.door.shut() => {}
            () = super::unused::unused(self) => {}
        }
    }
}

#[cfg(all(test, unix))]
#[path = "leave_tests.rs"]
mod tests;
