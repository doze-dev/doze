//! `kill [-s SIGNAL] NAME…`: a signal to each container's own process (`container.signal`), SIGKILL unless another is
//! named. One that would end a doze stack's container is not sent behind its daemon's back, which would take it for a
//! crash.

use super::Run;
use super::verbs::{Each, find, needs_running};
use super::wait::{self, Wait};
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

/// How long the engine may take to pass a signal on: its machine takes it at once, or hangs.
const PASSED_ON: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 15 });

fn one(x: &mut Run<'_, '_>, conn: &mut Conn, name: &str, signal: &str) -> Result<Acted, Problem> {
    let inv = x.inv;
    let before = find(conn, name, inv)?;
    if let Some(p) = verbs::kill_refusal(&before, ends(signal), inv) {
        return Err(p);
    }
    let op = Op::ContainerSignal {
        container: before.id.clone(),
        signal: signal.to_owned(),
    };
    let to = format!("to signal {}", before.name);
    let quick = Wait {
        to: &to,
        wakes: false,
        usually: None,
    };
    let (sent, _) = wait::said(x, quick, || conn.call_within(op, PASSED_ON))?;
    match sent {
        Some(Ok(_)) => {}
        Some(Err(f)) => return Err(needs_running(conn, (&f, &before.id), inv)),
        None => return Err(verbs::machine_hangs(&before.name, PASSED_ON, inv)),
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
    conn.0.give_up_at(Instant::now() + PASSED_ON);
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
    let mut each = Each::new();
    for name in &k.names {
        // Each on its own: one that got no answer leaves its connection of no use.
        let r = Conn::open(x, &place).and_then(|mut conn| one(x, &mut conn, name, &k.signal));
        each.take(x, r.map(|a| (a, Vec::new())));
    }
    each.done()
}
