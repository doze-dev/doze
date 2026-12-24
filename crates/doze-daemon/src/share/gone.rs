//! A shared container deleted, or emptied: the two acts that nobody can take back.
//!
//! One is deleted only when no project uses it. Emptying one that is used is not built here yet, and refused: its
//! volumes are deleted by the machinery of `doze reset` for containers, which is on a branch of its own. It goes into
//! [`reset`]: the gate shut (`crate::gate`), the container and its volumes deleted, and at its next start `fresh.rs` sees
//! data nobody knows.

use super::absent::Absent;
use super::words;
use crate::Daemon;
use crate::unary::failed;
use doze_control::{Response, fault};

/// The `reset` op on the shared container `name`.
pub(crate) async fn reset(d: &Daemon, name: &str) -> Response {
    let listed = match &d.inner.shares {
        Some(shares) => shares.listed(name).await,
        None => Ok(None),
    };
    match listed {
        Ok(Some(_)) => failed(
            &format!("this doze cannot delete the data in the shared container {name} yet"),
            "",
        ),
        Ok(None) => failed(&words::unknown(name), fault::NOT_FOUND),
        Err(why) => failed(&why, ""),
    }
}

/// The `remove` op: the container out of the daemon, the engine and the record, in this order. Its volumes stay, and are
/// named in the answer.
pub(crate) async fn remove(d: &Daemon, name: &str, wipe: bool) -> Response {
    let (Some(host), Some(shares)) = (&d.inner.host, &d.inner.shares) else {
        return failed("this daemon shares nothing", fault::USAGE);
    };
    let _turn = host.turn(name).await;
    let listed = match shares.listed(name).await {
        Ok(Some(l)) => l,
        Ok(None) => return failed(&words::unknown(name), fault::NOT_FOUND),
        Err(why) => return failed(&why, ""),
    };
    if !listed.projects.is_empty() {
        return failed(&words::in_use(name, &listed.projects), fault::IN_USE);
    }
    if wipe {
        let why = "this doze cannot delete the volumes of a shared container yet; without that, the container goes and they stay";
        return failed(why, "");
    }
    if d.engine().get(name).is_some() {
        let gone = crate::live::remove(d, name, false).await;
        if !gone.ok {
            return gone;
        }
    }
    // One that could not be here may be in the containers engine all the same.
    let container = match d.inner.containers.of_block(name) {
        Some(c) => Some(c),
        None => {
            let remains = listed.settings.remains().instance(name);
            match remains.and_then(|i| host.made(&i, shares)) {
                Ok(made) => made.container,
                Err(why) => return failed(&words::not_gone(name, &why), ""),
            }
        }
    };
    let volumes = container.as_ref().map(|c| c.want().volumes.clone());
    if let Some(c) = container {
        match d.heavy(move || c.remove_there()).await {
            Ok(Ok(())) => {}
            // It is still on the record, so the next daemon has it, and it can be asked again.
            Ok(Err(why)) | Err(why) => return failed(&words::not_gone(name, &why), ""),
        }
    }
    d.inner.containers.remove(name);
    shares.take(name);
    if let Err(why) = shares.drop_unused(name).await {
        // On the record it still is, so it comes back.
        let again = shares.readable(name);
        shares.absent(
            name,
            Some(Absent {
                why: why.clone(),
                again,
            }),
        );
        return failed(&why, "");
    }
    shares.absent(name, None);
    Response {
        ok: true,
        result: words::removed(name, &volumes.unwrap_or_default()),
        ..Response::default()
    }
}
