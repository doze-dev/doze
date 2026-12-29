//! A running stack's daemon made to read doze.hcl again. The daemon reads doze.hcl once, when it starts, so a block
//! added, removed or changed since then is not part of the running stack until it starts again. `doze up` stops it and starts it again from the file as it is now, the caller holding the stack lock; what was
//! awake is handed back to be woken again, and what a restart does not carry over is named.
//!
//! A block's `url` is the exception: it changes nothing that runs, so the daemon reads it again itself ([`urls`]).
//!
//! Not done: changing only what differs in the running daemon (an instance added, taken out or replaced while the
//! rest keep running). A restart stops every service of the stack for a moment; their data stays.

use crate::cmd::{down, shares, up};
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
        && crate::cmd::drift::Drift::of(stack, cfg, conn)
            .urls()
            .is_none()
}

/// How a refusal leaves the stack.
const UNTOUCHED: &str = "the running stack goes on as it is: nothing was stopped";

/// The daemon after a restart, and what the old one held.
pub(crate) struct Restarted {
    /// The new daemon.
    pub(crate) conn: Connection,
    /// What was awake (declared in doze.hcl), to wake again.
    pub(crate) awake: Vec<String>,
    /// What a restart does not carry over, each said as a person would: `db's pin`, `web being off`.
    pub(crate) lost: Vec<String>,
}

/// Refuses a doze.hcl the new daemon would not start with ([`whole::starts`]), as this command reads it (its `--var`s),
/// before the running one is stopped for it.
pub(crate) fn judge(ctx: &Ctx<'_>, stack: &Stack) -> Result<(), Diagnostic> {
    whole::starts(ctx, &stack.loader, &stack.project)
        .map(|_| ())
        .map_err(|d| d.note(UNTOUCHED))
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
    let cfg = stack.loader.shape(&stack.project)?;
    shares::judge(ctx, &cfg, None, UNTOUCHED)?;
    let snap = stack::snapshot(&conn)?;
    let awake: Vec<String> = snap
        .instances
        .iter()
        .filter(|v| v.declared && crate::cmd::status::awake(&v.state))
        .map(|v| v.name.clone())
        .collect();
    let back = crate::after_restart::runs_asleep(stack.key.dir());
    let lost = lost(&snap, back);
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
    if !down::stop(&stack.key, pid, &mut down::on(ctx))? {
        return Err(Diagnostic::new(
            ids::DAEMON_REFUSED,
            "the daemon could not be restarted (it is another user's)",
        )
        .fix(&fix));
    }
    down::clear(&down::leftovers(&stack.key));
    let conn = again(ctx, mode, stack, back)?;
    Ok(Restarted { conn, awake, lost })
}

fn again(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    stack: &Stack,
    back: bool,
) -> Result<Connection, Diagnostic> {
    let how = match back {
        true => up::How::InItsPlace,
        false => up::How::Person,
    };
    up::start(ctx, mode, stack, how).map_err(|d| {
        d.note("the old daemon was stopped: the stack is down now")
            .fix("doze up")
    })
}

/// Puts a daemon with this terminal's environment in the place of the one that brought the project back after a restart,
/// unless anything is awake or somebody is being served: the daemon itself decides that, so nobody is cut off. The
/// connection to the one that runs then, and whether it is a new one. The caller holds the stack lock.
pub(crate) fn in_its_place(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    stack: &Stack,
    conn: Connection,
) -> Result<(Connection, bool), Diagnostic> {
    judge(ctx, stack)?;
    let pid = down::identify(&stack.key);
    let stays = conn.give_way().is_err();
    drop(conn);
    // It is in use, or could not say: where it runs on, it is left alone.
    if stays && let Some(conn) = stack.open(mode.timeout)? {
        return Ok((conn, false));
    }
    if let Some(pid) = pid {
        down::stop(&stack.key, pid, &mut down::on(ctx))?;
    }
    down::clear(&down::leftovers(&stack.key));
    again(ctx, mode, stack, true).map(|conn| (conn, true))
}

/// What a restart loses, as the warning names it: what an older daemon had added while it ran, pins, and what `doze off`
/// turned off (its look is off: the daemon holds that, not doze.hcl). `back`: the daemon had brought the project back after a
/// restart, and the new one has its pins and what was off.
pub(crate) fn lost(snap: &doze_control::Snapshot, back: bool) -> Vec<String> {
    snap.instances
        .iter()
        .filter_map(|v| match () {
            () if !v.declared => Some(format!("{} (not in doze.hcl)", v.name)),
            () if back => None,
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
