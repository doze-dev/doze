//! `stop` and `start` of a container a doze stack owns: its stack's daemon turns it off, as `doze off <block>` in the
//! stack's folder does, and turns it on and wakes it, as `doze on <block>` then `doze wake <block>` do (the app's Turn
//! on, its switch). The engine is never asked behind the stack's back: a stop it did not ask for reads to the stack as a
//! crash. With doze not running the stack nothing is sent (exit 7, `doze up`); `dzc` alone reaches no stack and says
//! what to type ([`crate::Host::stack_verb`]).

use super::verbs::find;
use crate::place::Conn;
use crate::render::verbs::Acted;
use crate::{Host, StackRefused};
use doze_containers_client::control::ContainerPhase;
use doze_containers_view::Container;
use doze_containers_view::problem::Problem;
use doze_containers_view::stack::{Routed, StackVerb, route};
use doze_containers_view::verbs::Did;
use doze_containers_view::{Invocation, Line};
use std::io::Write;

/// What was done to a stack's container, and the lines that say its stack did it.
pub(crate) type Turned = (Acted, Vec<Line>);

/// Asks `r` of its stack's daemon, or says why it was not done.
pub(crate) fn ask(host: &dyn Host, r: &Routed, inv: &Invocation) -> Result<(), Problem> {
    match host.stack_verb(&r.stack, &r.block, r.verb) {
        Ok(()) => Ok(()),
        Err(StackRefused::Down) => Err(r.down()),
        Err(StackRefused::Unreached) => Err(r.unreached(inv)),
        Err(StackRefused::Said(p)) => Err(p),
    }
}

/// Says so before a stack's daemon stops a container in its first start, which that cuts; whether it is one.
pub(crate) fn warned(host: &dyn Host, err: &mut dyn Write, (stack, block): (&str, &str)) -> bool {
    let said = host.cuts_first_start(stack, block);
    if let Some(said) = &said {
        let _ = writeln!(err, "{said}");
    }
    said.is_some()
}

/// The container as the engine keeps it once its stack said it did `r` (what it was when the read fails): refused
/// when a sleep or an off left it awake, so a stack's daemon that was wrong about it is never reported as done.
pub(crate) fn checked(
    conn: &mut Conn,
    host: &dyn Host,
    r: &Routed,
    before: Container,
    inv: &Invocation,
) -> Result<Container, Problem> {
    let Ok(now) = find(conn, &before.name, inv) else {
        return Ok(before);
    };
    match r.not_done(&now, !host.stack_follows_engine(&r.stack, &r.block)) {
        Some(p) => Err(p),
        None => Ok(now),
    }
}

/// The line said once its stack did `r`.
pub(crate) fn said(r: &Routed) -> Line {
    Line::new().dim(r.done())
}

/// `stop` of a stack's container: turned off. `None`: no stack owns it, and the engine stops it.
pub(crate) fn off(
    conn: &mut Conn,
    (host, err): (&dyn Host, &mut dyn Write),
    before: Container,
    inv: &Invocation,
) -> Option<Result<Turned, Problem>> {
    let r = route(&before, StackVerb::Off)?;
    warned(host, err, (&r.stack, &r.block));
    Some(ask(host, &r, inv).and_then(|()| {
        let view = checked(conn, host, &r, before, inv)?;
        let acted = Acted {
            view,
            did: Did::TurnedOff,
            took_ms: None,
        };
        Ok((acted, vec![said(&r)]))
    }))
}

/// `start` of a stack's container that is not up: turned on, then woken. `None`: no stack owns it, or it is up (the
/// engine says it was already running).
pub(crate) fn on(
    conn: &mut Conn,
    host: &dyn Host,
    before: Container,
    inv: &Invocation,
) -> Option<Result<Turned, Problem>> {
    let asleep = before.phase == ContainerPhase::Asleep;
    if !asleep
        && !matches!(
            before.phase,
            ContainerPhase::Created | ContainerPhase::Exited
        )
    {
        return None;
    }
    let on = route(&before, StackVerb::On)?;
    let wake = Routed {
        verb: StackVerb::Wake,
        ..on.clone()
    };
    let asked = ask(host, &on, inv).and_then(|()| ask(host, &wake, inv));
    Some(asked.map(|()| {
        let view = find(conn, &before.name, inv).unwrap_or(before);
        let did = if asleep { Did::Woke } else { Did::Started };
        let acted = Acted {
            view,
            did,
            took_ms: None,
        };
        (acted, vec![said(&on), said(&wake)])
    }))
}
