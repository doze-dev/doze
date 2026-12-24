//! A running stack's daemon made to read doze.hcl again. The daemon reads doze.hcl once, when it starts, so a block
//! added, removed or changed since then is not part of the running stack until it starts again. `doze up` and
//! `doze migrate` stop it and start it again from the file as it is now, the caller holding the stack lock; what was
//! awake is handed back to be woken again, and what a restart does not carry over is named.
//!
//! A block's `url` is the exception: it changes nothing that runs, so the daemon reads it again itself ([`urls`]).
//!
//! Not done: changing only what differs in the running daemon (an instance added, taken out or replaced while the
//! rest keep running). A restart stops every service of the stack for a moment; their data stays.

use crate::cmd::{down, up};
use crate::config::whole;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::Mode;
use crate::stack::{self, Stack};
use doze_control::{Connection, Op, Request};

/// Has the running daemon read the `url`s of doze.hcl again, nothing restarted; whether it then runs the file as `cfg`
/// has it. Not when it refuses (an older doze does not know the op), nor when it reads the file otherwise than this
/// command does (`--var`): a restart is then what brings the two together.
pub(crate) fn urls(stack: &Stack, cfg: &doze_config::Config, conn: &Connection) -> bool {
    conn.call(Request::op(Op::Reread)).is_ok()
        && crate::cmd::sync::Drift::of(stack, cfg).urls().is_none()
}

/// The daemon after a restart, and what the old one held.
pub(crate) struct Restarted {
    /// The new daemon.
    pub(crate) conn: Connection,
    /// What was awake (declared in doze.hcl), to wake again.
    pub(crate) awake: Vec<String>,
    /// What a restart does not carry over, each said as a person would: `api (added with doze add)`, `db's pin`.
    pub(crate) lost: Vec<String>,
}

/// Refuses a doze.hcl the new daemon would not start with ([`whole::starts`]), as this command reads it (its `--var`s),
/// before the running one is stopped for it.
pub(crate) fn judge(ctx: &Ctx<'_>, stack: &Stack) -> Result<(), Diagnostic> {
    whole::starts(ctx, &stack.loader, &stack.project)
        .map(|_| ())
        .map_err(|d| d.note("the running stack goes on as it is: nothing was stopped"))
}

/// Refuses a stack that cannot have the shared containers its doze.hcl asks for, before the running one is stopped.
pub(crate) fn shared(ctx: &Ctx<'_>, stack: &Stack) -> Result<(), Diagnostic> {
    // With no program to run, the start itself says so.
    let Some(exe) = ctx.host.daemon_exe() else {
        return Ok(());
    };
    let cfg = stack.loader.shape(&stack.project)?;
    let refused = doze_daemon::shares::refusals(&cfg, &ctx.home, exe, crate::ctx::VERSION);
    let Some(first) = refused.first() else {
        return Ok(());
    };
    let all: Vec<String> = refused.iter().map(ToString::to_string).collect();
    Err(Diagnostic::new(ids::DAEMON_REFUSED, all.join("; "))
        .note("the running stack goes on as it is: nothing was stopped")
        .fix(first.fix()))
}

/// Stops the stack's daemon and starts it again from doze.hcl as it is now, unless the new one would refuse it
/// ([`judge`]): then nothing is stopped. The caller holds the stack lock. `why`
/// says why in a refusal (`search's block changed since the daemon started`); `then` is the command to run after a
/// manual restart (`doze up`).
pub(crate) fn restart(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    stack: &Stack,
    conn: Connection,
    (why, then): (&str, &str),
) -> Result<Restarted, Diagnostic> {
    judge(ctx, stack)?;
    shared(ctx, stack)?;
    let snap = stack::snapshot(&conn)?;
    let awake: Vec<String> = snap
        .instances
        .iter()
        .filter(|v| v.declared && crate::cmd::status::awake(&v.state))
        .map(|v| v.name.clone())
        .collect();
    let lost = lost(&snap);
    drop(conn);
    let fix = format!("doze down && doze up, then {then}");
    let pid = down::identify(&stack.key).ok_or_else(|| {
        Diagnostic::new(
            ids::DAEMON_REFUSED,
            format!("{why}, and its pid file names no daemon doze started"),
        )
        .note("the daemon reads doze.hcl when it starts")
        .fix(&fix)
    })?;
    if !down::stop(pid)? {
        return Err(Diagnostic::new(
            ids::DAEMON_REFUSED,
            "the daemon could not be restarted (it is another user's)",
        )
        .fix(&fix));
    }
    down::clear(&down::leftovers(&stack.key));
    let conn = up::start(ctx, mode, stack).map_err(|d| {
        d.note("the old daemon was stopped: the stack is down now")
            .fix("doze up")
    })?;
    Ok(Restarted { conn, awake, lost })
}

/// What a restart loses, as the warning names it: what `doze add` added, pins, and what `doze off` turned off (its
/// look is off: the daemon holds that, not doze.hcl).
pub(crate) fn lost(snap: &doze_control::Snapshot) -> Vec<String> {
    snap.instances
        .iter()
        .filter_map(|v| match () {
            () if !v.declared => Some(format!("{} (added with doze add)", v.name)),
            () if v.keep_awake => Some(format!("{}'s pin", v.name)),
            () if doze_control::words::look(v) == doze_display::Look::Off => {
                Some(format!("{} being off", v.name))
            }
            () => None,
        })
        .collect()
}

/// The line said after a restart: why, and what was not carried over.
pub(crate) fn said(why: &str, lost: &[String]) -> String {
    let mut line = format!("restarted the doze daemon: {why}");
    if !lost.is_empty() {
        line.push_str(&format!("; not carried over: {}", lost.join(", ")));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::said;

    #[test]
    fn the_line_says_why_and_what_was_not_carried_over() {
        assert_eq!(
            said("search is new in doze.hcl", &[]),
            "restarted the doze daemon: search is new in doze.hcl"
        );
        assert_eq!(
            said("db's block changed since it started", &["db's pin".into()]),
            "restarted the doze daemon: db's block changed since it started; not carried over: db's pin"
        );
    }
}
