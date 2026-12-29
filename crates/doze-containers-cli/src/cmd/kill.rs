//! `kill [-s SIGNAL] NAME…`: a signal to each container's own process (`container.signal`), SIGKILL unless another is
//! named. One that would end a doze stack's container is not sent behind its daemon's back, which would take it for a
//! crash.

use super::Run;
use super::verbs::{Each, find, needs_running};
use crate::args::KillArgs;
use crate::out::Outcome;
use crate::place::{self, Conn};
use crate::render::verbs::Acted;
use doze_containers_client::control::Op;
use doze_containers_view::problem::Problem;
use doze_containers_view::verbs::{self, Did};
use doze_containers_view::{Container, Invocation, container};
use std::time::{Duration, Instant};

/// How long a killed container is looked at until it is down, to say it as it is.
const DOWN: Duration = Duration::from_secs(2);

/// Whether `signal` is the one that no program can refuse.
fn ends(signal: &str) -> bool {
    let name = signal.to_ascii_uppercase();
    matches!(name.strip_prefix("SIG").unwrap_or(&name), "KILL" | "9")
}

fn one(conn: &mut Conn, name: &str, signal: &str, inv: &Invocation) -> Result<Acted, Problem> {
    let before = find(conn, name, inv)?;
    if let Some(p) = verbs::kill_refusal(&before, ends(signal), inv) {
        return Err(p);
    }
    let op = Op::ContainerSignal {
        container: before.id.clone(),
        signal: signal.to_owned(),
    };
    if let Err(f) = conn.try_call(op) {
        return Err(needs_running(conn, (&f, &before.id), inv));
    }
    let did = match ends(signal) {
        true => Did::Killed,
        false => Did::Signalled,
    };
    Ok(Acted {
        view: after(conn, before, did, inv),
        did,
        took_ms: None,
    })
}

/// The container as the signal left it; as it was, when it went with its end (`--rm`).
fn after(conn: &mut Conn, before: Container, did: Did, inv: &Invocation) -> Container {
    let since = Instant::now();
    loop {
        match find(conn, &before.id, inv) {
            Ok(c) if did == Did::Killed && container::is_awake(&c) && since.elapsed() < DOWN => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(c) => return c,
            Err(_) => return before,
        }
    }
}

pub(crate) fn kill(x: &mut Run<'_, '_>, k: &KillArgs) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let mut each = Each::new();
    for name in &k.names {
        let r = one(&mut conn, name, &k.signal, x.inv);
        each.take(x, r.map(|a| (a, Vec::new())));
    }
    each.done()
}
