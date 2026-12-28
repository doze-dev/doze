//! `doze reset <name…>`: deletes the data; asks first, or needs `-y` with no terminal.
//!
//! A container's data is in the containers engine, so what goes and what is left is asked for first (the daemon's
//! `resetplan`; from doze.hcl while no daemon runs): the dry run and the question name each volume and folder, and one
//! that cannot be reset is refused before anything is asked or stopped. The names listed go with the reset, which
//! deletes nothing else. A daemon with no `resetplan` is an older doze, whose reset says a container's data is gone and
//! leaves its volumes: it is not asked to.

use crate::cli::args::SomeNames;
use crate::cmd::ask::Asker;
use crate::cmd::dry;
use crate::cmd::let_go;
use crate::cmd::report::Report;
use crate::cmd::verbs::Looked;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::shared;
use crate::stack;
use crate::view::View;
use doze_containers_cli::SharedAct;
use doze_control::{Error, InstanceView, Request};
use doze_daemon::container::let_go::Asked;
use doze_display::Reset;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

/// One name, and for a container what its reset would do.
pub(crate) type Target = (String, Option<Reset>);

pub(crate) fn reset(ctx: &mut Ctx<'_>, mode: &Mode, a: &SomeNames) -> Outcome {
    let names = stack::unique(&a.names);
    let looked = Looked::new(ctx, mode, &names)?;
    shared::not_for_one(&looked.snap.instances, &names, SharedAct::Reset)?;
    let mut targets = targets(&looked, &names)?;
    if a.dry.dry_run {
        let plan = dry::reset(&looked.snap, &targets);
        return Ok(Done::ok(View::Plan(looked.planned(plan))));
    }
    if refused(&targets).is_some() && ctx.interactive() && !mode.json {
        let cfg = looked.stack.loader.shape(&looked.stack.project)?;
        if let Some(declined) = let_go::ask(ctx, mode, (&cfg, &names), Asked::Reset)? {
            return Ok(declined);
        }
        targets = self::targets(&looked, &names)?;
    }
    if let Some((name, r)) = refused(&targets) {
        return Err(Diagnostic::new(
            ids::DAEMON_REFUSED,
            format!("{name} cannot be reset now, and this removed nothing"),
        )
        .note(r.refused.clone())
        .fix(format!(
            "doze reset {name}, once what is in the way is gone"
        )));
    }
    let r = Report::new(mode);
    let holds = Holds::of(&looked, &targets);
    if !mode.yes && !confirm(ctx, mode, &targets, &holds)? {
        r.say(ctx.out, &mode.out().dim("nothing was reset"));
        return Ok(Done::ok(View::Verbs(r)));
    }
    let users = users(&looked.snap.instances, &targets);
    // Asked first, as Go asks: nothing is started for a reset the user declines.
    let (_, ask) = looked.connect(ctx, mode, "doze reset")?;
    let done = each(ctx, mode, &ask, r, (&targets, &holds))?;
    if done.problem.is_none() {
        for line in users {
            super::backup::say(ctx, mode, &line);
        }
    }
    Ok(done)
}

/// What the targets that are no containers have: a container's reset is a list of its own.
struct Holds {
    /// Their data folder goes.
    data: Vec<String>,
    /// There is nothing in it: an app that writes nowhere, a module that never started.
    none: Vec<String>,
    /// Those with something to lose, containers too: what a backup copies.
    to_lose: Vec<String>,
}

impl Holds {
    fn of(looked: &Looked, targets: &[Target]) -> Holds {
        let folder = |name: &str| {
            let v = looked.snap.instances.iter().find(|v| v.name == name)?;
            (!v.data_dir.is_empty()).then(|| Path::new(&v.data_dir))
        };
        let (mut data, mut none, mut to_lose) = (Vec::new(), Vec::new(), Vec::new());
        for (name, reset) in targets {
            let loses = match reset {
                Some(r) => r.deletes.iter().any(|d| d.what != "container"),
                None => {
                    let empty = folder(name).is_some_and(holds_nothing);
                    if empty { &mut none } else { &mut data }.push(name.clone());
                    !empty
                }
            };
            if loses {
                to_lose.push(name.clone());
            }
        }
        Holds {
            data,
            none,
            to_lose,
        }
    }
}

/// Whether there is no file under `dir`. A folder that cannot be read may hold some.
fn holds_nothing(dir: &Path) -> bool {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
    };
    entries.into_iter().all(|e| {
        e.is_ok_and(|e| e.file_type().is_ok_and(|t| t.is_dir()) && holds_nothing(&e.path()))
    })
}

pub(crate) fn refused(targets: &[Target]) -> Option<(&String, &Reset)> {
    targets
        .iter()
        .filter_map(|(n, r)| Some((n, r.as_ref()?)))
        .find(|(_, r)| !r.refused.is_empty())
}

/// Each name with, for a container, what its reset would do.
fn targets(looked: &Looked, names: &[String]) -> Result<Vec<Target>, Diagnostic> {
    names
        .iter()
        .map(|n| Ok((n.clone(), plan(looked, n)?)))
        .collect()
}

fn plan(looked: &Looked, name: &str) -> Result<Option<Reset>, Diagnostic> {
    let is_container = |v: &&InstanceView| v.name == name && v.kind == "container";
    if !looked.snap.instances.iter().any(|v| is_container(&v)) {
        return Ok(None);
    }
    let Some(conn) = &looked.conn else {
        let cfg = looked.stack.loader.shape(&looked.stack.project)?;
        return Ok(doze_daemon::reset_plan::declared(&cfg, name).map(|v| v.words()));
    };
    match conn.reset_plan(name) {
        Ok(v) => Ok(Some(v.words())),
        Err(Error::Daemon { message, .. }) if message.starts_with("unknown op") => {
            Err(Diagnostic::new(
                ids::DAEMON_REFUSED,
                format!("the stack's daemon is from an older doze, whose reset leaves a container's volumes: {name} was not reset"),
            )
            .fix("doze down, then doze up"))
        }
        Err(e) => Err(stack::daemon_error(&e, Some(name))),
    }
}

/// The lines under the question: what a reset of each container deletes, leaves and runs again.
fn listed(targets: &[Target], home: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    for (name, r) in targets.iter().filter_map(|(n, r)| Some((n, r.as_ref()?))) {
        match r.deletes_said(home) {
            none if none.is_empty() => out.push(format!("{name}: there is nothing to delete")),
            all => out.push(format!("{name}: deletes {all}")),
        }
        if !r.leaves.is_empty() {
            out.push(format!("{name}: leaves {}", r.leaves_said(home)));
        }
        out.push(format!("{name}: {}", r.next_said()));
    }
    out
}

/// Asks on a terminal; refuses (exit 9) where no one can answer.
fn confirm(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    targets: &[Target],
    holds: &Holds,
) -> Result<bool, Diagnostic> {
    let names: Vec<&str> = targets.iter().map(|(n, _)| n.as_str()).collect();
    let home = doze_display::home();
    let lines = listed(targets, home.as_deref());
    let copy = format!("doze backup {}", holds.to_lose.join(" "));
    if ctx.interactive() && !mode.json {
        let mut ask = lines.iter().fold(String::new(), |mut s, l| {
            let _ = writeln!(s, "{l}");
            s
        });
        if !holds.to_lose.is_empty() {
            let _ = writeln!(ask, "To keep a copy, say no and run this first: {copy}");
        }
        let _ = write!(ask, "Reset {}?", names.join(", "));
        // What is not a container has no list: its data folder goes, as the sentence says.
        if !holds.data.is_empty() {
            let whose = match lines.is_empty() && holds.none.is_empty() {
                true => "The data".to_owned(),
                false => format!("The data of {}", holds.data.join(", ")),
            };
            let _ = write!(ask, " {whose} is deleted; the next wake starts with none.");
        }
        if !holds.none.is_empty() {
            let _ = write!(ask, " {}.", has_none(&holds.none));
        }
        let _ = write!(ctx.err, "{ask} [y/N] ");
        let _ = ctx.err.flush();
        if let Some(yes) = ctx.host.ask() {
            return Ok(yes);
        }
    }
    let mut d = Diagnostic::new(ids::NEEDS_YES, "reset deletes data and will not guess");
    match holds.data.as_slice() {
        [] => {}
        [one] => {
            d = d.note(format!(
                "{one} loses its data; it starts fresh on its next wake"
            ));
        }
        many => {
            d = d.note(format!(
                "{} lose their data; each starts fresh on its next wake",
                many.join(", ")
            ));
        }
    }
    if !holds.none.is_empty() {
        d = d.note(has_none(&holds.none));
    }
    let mut fix = String::new();
    if !holds.to_lose.is_empty() {
        let _ = write!(fix, "{copy} keeps a copy first · ");
    }
    let _ = write!(
        fix,
        "doze reset -y {} · --dry-run shows what goes",
        names.join(" ")
    );
    Err(lines.into_iter().fold(d, Diagnostic::note).fix(fix))
}

fn has_none(names: &[String]) -> String {
    match names {
        [one] => format!("{one} has no data here: nothing is deleted, and it starts anew"),
        many => format!(
            "{} have no data here: nothing is deleted, and they start anew",
            many.join(", ")
        ),
    }
}

/// What runs on the data that goes, each with what to do: it goes on with what it had in hand, and fails at what is gone.
fn users(all: &[InstanceView], targets: &[Target]) -> Vec<String> {
    let goes = |n: &String| targets.iter().any(|(t, _)| t == n);
    let up = all
        .iter()
        .filter(|v| crate::cmd::status::awake(&v.state) && !goes(&v.name));
    up.filter_map(|v| {
        let of = v.needs.iter().find(|n| goes(n))?;
        Some(format!("{} is using {of}: doze restart {}", v.name, v.name))
    })
    .collect()
}

/// Resets each in turn, a line for each: for a container, what the daemon says went and what is left. The daemon is
/// told what was listed (with `-y` too, which agrees to the plan just read), and deletes nothing else.
fn each(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    ask: &Asker,
    mut r: Report,
    (targets, holds): (&[Target], &Holds),
) -> Outcome {
    let home = doze_display::home();
    for (name, plan) in targets {
        let request = Request::reset(name, plan.as_ref().map(Reset::agreed));
        let asked = ask.call_while(request, mode.timeout, &mut || {});
        let did = match asked {
            Ok(answer) => answer.reset.map(|v| v.words()),
            Err(stop) => {
                let d = r.stopped(name, &stop);
                return Ok(Done {
                    view: View::Verbs(r),
                    problem: Some(d),
                });
            }
        };
        match did {
            Some(did) => r.reset(ctx.out, name, &did, &did.done(home.as_deref())),
            None => {
                let line = match holds.none.contains(name) {
                    true => "reset — it had no data; the next wake starts it anew",
                    false => "reset — its data is gone; the next wake starts with none",
                };
                r.ok(ctx.out, name, "reset", line, Duration::ZERO);
            }
        }
    }
    Ok(Done::ok(View::Verbs(r)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn what_runs_on_the_data_is_told_with_how_to_start_it_again() {
        let v = |name: &str, state: &str, needs: &[&str]| InstanceView {
            name: name.into(),
            state: state.into(),
            needs: needs.iter().map(|n| (*n).to_owned()).collect(),
            ..InstanceView::default()
        };
        let all = [
            v("db", "active", &[]),
            v("web", "idle", &["cache", "db"]),
            v("asleep", "reaped", &["db"]),
            v("mail", "active", &["cache"]),
        ];
        let of = |n: &str| (n.to_owned(), None);
        assert_eq!(
            users(&all, &[of("db")]),
            ["web is using db: doze restart web"]
        );
        assert!(users(&all, &[of("db"), of("web")]).is_empty());
    }

    #[test]
    fn a_folder_holds_nothing_only_where_that_is_known() {
        let d = std::env::temp_dir().join(format!("doze-reset-none-{}", std::process::id()));
        assert!(holds_nothing(&d.join("never")));
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        assert!(holds_nothing(&d));
        std::fs::write(d.join("a/b/c"), "").unwrap();
        assert!(!holds_nothing(&d));
        assert!(!holds_nothing(&d.join("a/b/c")), "it is no folder");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
