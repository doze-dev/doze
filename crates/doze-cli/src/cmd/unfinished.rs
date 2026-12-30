//! `doze up` where the first start of a container was not finished, and its volume holds a part of a set-up: the daemon does
//! not start it (`doze_daemon::container::unfinished`), and only a person can say what becomes of what is there. At a
//! terminal that is asked, once everything else is up; without one it is a refusal with the ways out. What does not need the
//! container is started all the same, and what does is not tried.

use crate::cmd::ask::Asker;
use crate::cmd::report::Report;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::Mode;
use crate::shared;
use crate::stack::daemon_error;
use doze_config::Config;
use doze_control::{Connection, Error, InstanceView, Op, Request, Snapshot};
use doze_daemon::container::unfinished;

/// What an `up` did not start for that.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Refused {
    /// Each with why, as the daemon said it.
    pub(crate) blocks: Vec<(String, String)>,
    /// What needs one of them, each with the one it waits for.
    pub(crate) waits: Vec<(String, String)>,
}

impl Refused {
    /// Takes the failure `e` of `name`, when it is that. `instances`: the stack, for what needs it.
    pub(crate) fn takes(&mut self, name: &str, e: &Error) -> bool {
        let why = e.to_string();
        if !unfinished::is_refusal(&why) {
            return false;
        }
        self.blocks.push((name.to_owned(), why));
        true
    }

    /// The one of these that `name` needs, through others too.
    pub(crate) fn needed_by(&self, name: &str, instances: &[InstanceView]) -> Option<String> {
        let mut open = vec![name.to_owned()];
        let mut seen = std::collections::BTreeSet::new();
        while let Some(n) = open.pop() {
            if !seen.insert(n.clone()) {
                continue;
            }
            if n != name && self.blocks.iter().any(|(b, _)| *b == n) {
                return Some(n);
            }
            let of = instances.iter().find(|v| v.name == n);
            open.extend(of.into_iter().flat_map(|v| v.needs.iter().cloned()));
        }
        None
    }

    /// Whether `name` is not tried, for it needs one of these. `stack`: what is declared, once it is asked for.
    pub(crate) fn keeps(
        &mut self,
        name: &str,
        ask: &Asker,
        stack: &mut Option<Vec<InstanceView>>,
    ) -> bool {
        if self.is_empty() {
            return false;
        }
        let all = stack.get_or_insert_with(|| {
            let snap = ask.conn.snapshot();
            snap.map(|s| s.instances).unwrap_or_default()
        });
        let on = self.needed_by(name, all);
        self.waits
            .extend(on.iter().map(|on| (name.to_owned(), on.clone())));
        on.is_some()
    }

    /// `d`, why something else did not start, with these.
    pub(crate) fn noted(&self, d: Diagnostic) -> Diagnostic {
        let first = |why: &str| why.lines().next().unwrap_or_default().to_owned();
        let each = self
            .blocks
            .iter()
            .map(|(name, why)| format!("{name}: {}", first(why)));
        each.fold(d, Diagnostic::note)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// All of it, as the failure of the run.
    pub(crate) fn said(&self) -> Option<Diagnostic> {
        let mut each = self
            .blocks
            .iter()
            .map(|(name, why)| daemon_error(&refusal(why), Some(name)));
        let first = each.next()?;
        let d = each.fold(first, |d, other| {
            let fix = other.fix.clone().unwrap_or_default();
            d.note(other.message).note(fix)
        });
        let waits = self.waits.iter();
        Some(waits.fold(d, |d, (name, on)| {
            d.note(format!("{name} was not started: it needs {on}"))
        }))
    }

    /// Asks a person of each what becomes of it, and does that. What is to be started now, needs first.
    pub(crate) fn ask(
        &self,
        ctx: &mut Ctx<'_>,
        mode: &Mode,
        ask: &Asker,
        r: &mut Report,
    ) -> Result<Vec<String>, Diagnostic> {
        let all = ask.conn.snapshot().map(|s| s.instances).unwrap_or_default();
        let mut again = Vec::new();
        for (name, why) in &self.blocks {
            // Other projects' data is in a shared one: its own commands say whose, and ask.
            let shared = |v: &InstanceView| v.name == *name && !v.shared.is_empty();
            if !all.iter().any(shared) && one(ctx, mode, (ask, r), name, why)? {
                again.push(name.clone());
            }
        }
        let waits = self.waits.iter();
        let free = waits.filter(|(_, on)| again.contains(on));
        let free: Vec<String> = free.map(|(name, _)| name.clone()).collect();
        again.extend(free);
        Ok(again)
    }
}

/// `true`: `name` may start now.
fn one(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (ask, r): (&Asker, &mut Report),
    name: &str,
    why: &str,
) -> Result<bool, Diagnostic> {
    let failed = |e: &Error| daemon_error(e, Some(name));
    let plan = ask.conn.reset_plan(name).map_err(|e| failed(&e))?.words();
    let home = doze_display::home();
    let mut said = why.lines().filter(|l| !l.starts_with("fix: "));
    let _ = writeln!(ctx.err, "\n{}", said.next().unwrap_or_default());
    for line in said {
        let _ = writeln!(ctx.err, "  {line}");
    }
    let empty = match plan.refused.as_str() {
        "" => format!(
            "start it empty: deletes {}",
            plan.deletes_said(home.as_deref())
        ),
        why => format!("(it cannot be started empty now: {why})"),
    };
    let _ = writeln!(ctx.err, "  1  use it as it is; doze does not ask again");
    let _ = writeln!(ctx.err, "  2  {empty}");
    let _ = write!(ctx.err, "Which? (Enter: neither, and nothing changes) ");
    let _ = ctx.err.flush();
    match ctx.host.read_line().unwrap_or_default().trim() {
        "2" if plan.refused.is_empty() => {
            let request = Request::reset(name, Some(plan.agreed()));
            let done = ask.call_while(request, mode.timeout, &mut || {});
            let done = done.map_err(|stop| r.stopped(name, &stop))?;
            if let Some(did) = done.reset.map(|v| v.words()) {
                r.reset(ctx.out, name, &did, &did.done(home.as_deref()));
            }
            Ok(true)
        }
        "1" => {
            let request = Request::on(Op::AsItIs, name);
            ask.conn.call(request).map_err(|e| failed(&e))?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// `--as-is`: what is there of each of `names` is used from here on, and that is said.
pub(crate) fn use_as_is(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    conn: &Connection,
    names: &[String],
) -> Result<(), Diagnostic> {
    if names.is_empty() {
        return Ok(());
    }
    let snap = conn.snapshot().map_err(|e| daemon_error(&e, None))?;
    for name in names {
        let failed = |e: &Error| match e {
            Error::Daemon { message, .. } if message.starts_with("unknown op") => Diagnostic::new(
                ids::DAEMON_REFUSED,
                "the daemon is from an older doze, which cannot do this",
            )
            .fix("doze down, then doze up"),
            e => daemon_error(e, Some(name)),
        };
        let of = snap.instances.iter().find(|v| v.name == *name);
        let shares = of.map(|v| v.shared.clone()).filter(|s| !s.is_empty());
        let done = match shares {
            None => conn.call(Request::on(Op::AsItIs, name)),
            Some(shared) => match shared::open(&ctx.home, mode.timeout)? {
                Some(conn) => conn.call(Request::on(Op::AsItIs, &shared)),
                None => {
                    let what = "doze's daemon for shared containers is not running";
                    return Err(
                        Diagnostic::new(ids::DAEMON_REFUSED, what).fix("doze up, then again")
                    );
                }
            },
        };
        let done = done.map_err(|e| failed(&e))?;
        if !done.result.is_empty() && !mode.quiet {
            let _ = writeln!(ctx.err, "{name}: {}", done.result);
        }
    }
    Ok(())
}

/// Says, before `names` (none: all) are stopped, of which of them that cuts the first start short: the next start will ask.
/// `snap`: what runs, where a daemon says it.
pub(crate) fn says_what_is_cut(
    ctx: &mut Ctx<'_>,
    cfg: Option<&Config>,
    snap: Option<&Snapshot>,
    names: &[String],
) {
    for name in cut_by(cfg, snap, names) {
        let _ = writeln!(ctx.err, "{}", doze_daemon::container::cut_said(&name));
    }
}

/// Whether nothing of `v` runs, as its daemon says it, or as it is with none.
fn has_ended(v: &InstanceView) -> bool {
    use doze_display::State;
    match State::parse(&v.state) {
        State::Reaped | State::Failed | State::Error => true,
        State::Other(word) => word == doze_display::Look::Stopped.word(),
        _ => false,
    }
}

/// Of `views`, those that run no more and whose first start was not seen to finish.
pub(crate) fn cut_off(cfg: &Config, views: &[InstanceView]) -> Vec<String> {
    let mut all = doze_daemon::container::setting_up(cfg);
    all.retain(|name| views.iter().any(|v| v.name == *name && has_ended(v)));
    all
}

fn cut_by(cfg: Option<&Config>, snap: Option<&Snapshot>, names: &[String]) -> Vec<String> {
    let of = |name: &str| snap?.instances.iter().find(|v| v.name == name);
    let ended = |name: &str| of(name).is_some_and(has_ended);
    let all = cfg.into_iter().flat_map(doze_daemon::container::setting_up);
    all.filter(|n| !ended(n) && (names.is_empty() || names.contains(n)))
        .collect()
}

/// As the daemon answered it.
fn refusal(why: &str) -> Error {
    Error::Daemon {
        message: why.to_owned(),
        code: String::new(),
    }
}

#[cfg(test)]
#[path = "unfinished_tests.rs"]
mod tests;
