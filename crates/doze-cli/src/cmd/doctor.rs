//! `doze doctor`: what doze needs from this machine and this project, each said as it is (a tick only for what was
//! verified; what could not be checked is marked and makes the run partial, never "all checks passed"). F5 was the
//! Go doctor passing while the registry was down: the registry is checked here, host by host. The machine's parts
//! (the `.doze` names, this stack's domains, what was left behind) come from `doze_doctor`, as the repair that
//! `doze doctor --fix` runs does, so the report and the repair cannot disagree.

use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::paint::{Paint, pad};
use crate::registry::{FetchError, signed};
use crate::view::View;
use crate::{after_restart, lock, machine, platform, project};
use doze_doctor::{Check, State};
use serde::Serialize;

/// What `doctor` shows.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// Whether every check was verified fine (Go's `data.ok`).
    pub ok: bool,
    pub checks: Vec<Check>,
}

impl Report {
    pub(crate) fn new(checks: Vec<Check>) -> Report {
        Report {
            ok: checks.iter().all(|c| c.ok),
            checks,
        }
    }
}

/// `-v`: the authority's last history lines (when it was made, rotated or removed, by which program, pid and parent),
/// so a root nobody expected says what made it.
fn history(home: &std::path::Path) -> Vec<Check> {
    let lines = doze_names::ca_history::last(&doze_names::ca::ca_dir(home), HISTORY_LINES);
    if lines.is_empty() {
        return vec![Check::new(
            "ca history",
            State::Ok,
            "no history yet (an authority made before doze kept one, or none made)",
        )];
    }
    lines
        .into_iter()
        .map(|l| Check::new("ca history", State::Ok, l))
        .collect()
}

/// How many history lines `doze doctor -v` shows.
const HISTORY_LINES: usize = 8;

/// `repair`: make the safe repairs first (doctor repairs what is safe by default; `--look` only checks; what
/// needs the person still asks, through `--fix`).
pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, verbose: bool, repair: bool) -> Outcome {
    let tried = if repair {
        crate::cmd::repair::safe(ctx, &machine::machine(ctx))
    } else {
        Vec::new()
    };
    let mut checks = vec![
        Check::new("platform", State::Ok, platform::triple()),
        home(ctx),
    ];
    let found = project::find(&ctx.cwd, mode.config.as_deref());
    checks.extend(config(found.as_ref()));
    checks.push(registry(ctx));
    checks.extend(shell_path(
        ctx.var(doze_os::shell_env::NOTE_ENV).as_deref(),
        || ctx.host.shell_env(),
    ));
    let m = machine::machine(ctx);
    // A missing part is missing, in a project or not: Go called it a warning outside a project,
    // and the app then showed a machine that was not set up as one that only wanted a look.
    checks.extend(doze_doctor::names::checks(&m));
    checks.extend(doze_doctor::path::check(
        &m,
        ctx.host.exe().as_deref(),
        ctx.var("PATH").as_deref().map(std::ffi::OsStr::new),
    ));
    if let Some(p) = &found {
        checks.extend(engine(ctx, mode, p));
        checks.extend(daemon(ctx, mode, p));
    }
    // Every stack's domains, not this folder's alone: one verdict per stack, which the app reads as it is.
    let stacks = doze_doctor::domains::every(m.home(), found.as_ref().map(|p| p.dir.as_path()));
    checks.extend(doze_doctor::domains::checks_for(&m, &stacks));
    // This run's repairs are said by their own lines; the record's older ones after them.
    let made = tried
        .iter()
        .filter(|c| c.name.starts_with("fixed: "))
        .count();
    checks.extend(tried);
    checks.extend(crate::cmd::repair::fixed_lately(
        m.home(),
        ctx.unix_now(),
        made,
    ));
    checks.extend(shared_daemon(&ctx.home));
    checks.extend(crate::cmd::clashes::checks(&ctx.home));
    checks.extend(doze_doctor::leftovers::checks(m.home()));
    checks.extend(orphaned_state(&ctx.home));
    checks.extend(after_restart::item::check(ctx));
    checks.extend(after_restart::not_back(ctx));
    checks.extend(set_aside(&ctx.home));
    if verbose {
        checks.extend(history(m.home()));
    }
    let problem = problem(&checks, || crate::cmd::setup::fixes(&m, &stacks));
    Ok(Done {
        view: View::Doctor(Report::new(checks)),
        problem,
    })
}

/// What is wrong as a whole, when a check failed or could not be made.
/// `fixes`: whether `--fix` has something to do; nobody is sent there for nothing.
fn problem(checks: &[Check], fixes: impl FnOnce() -> bool) -> Option<Diagnostic> {
    let count = |s: State| checks.iter().filter(|c| c.state == s).count();
    if count(State::Fail) > 0 {
        Some(
            Diagnostic::new(
                ids::CHECKS_FAILED,
                "some checks need attention (marked ✗ above)",
            )
            .fix(if fixes() {
                "each ✗ says what it needs · doze doctor --fix sets up what it can (one password)"
            } else {
                "each ✗ says what it needs (doze doctor --fix has nothing to do about them)"
            }),
        )
    } else {
        let n = count(State::NotChecked);
        (n > 0).then(|| {
            Diagnostic::new(
                ids::NOT_ALL_CHECKED,
                format!(
                    "{} of {} checked; {n} could not be (marked ·)",
                    checks.len() - n,
                    checks.len()
                ),
            )
        })
    }
}

/// Whether the apps and tasks the Doze app starts get the person's `PATH`: what the app found, when it ran this doctor
/// (`note`, so the shell is not asked on every look), else the login shell asked now (`look`, never in a test).
fn shell_path(
    note: Option<&str>,
    look: impl FnOnce() -> Option<doze_os::shell_env::Found>,
) -> Option<Check> {
    let (state, said) = match note {
        Some(n) => match n.split_once(": ") {
            Some(("ok", said)) => (State::Ok, said.to_owned()),
            Some((_, said)) => (State::Warn, said.to_owned()),
            None => (State::Warn, n.to_owned()),
        },
        None => {
            let found = look()?;
            let state = if found.ok() { State::Ok } else { State::Warn };
            (
                state,
                format!("apps the Doze app starts get PATH {}", found.said()),
            )
        }
    };
    Some(Check::new("shell PATH", state, said))
}

/// State folders an older doze named another way (#186) whose project now has another slug: said, never moved (the
/// project's next `doze up` adopts its own; one whose record names a sibling stays for its owner to look at).
fn orphaned_state(home: &std::path::Path) -> Vec<Check> {
    doze_projects::legacy::orphans(home)
        .into_iter()
        .map(|o| {
            let (said, mut more) = match &o.owner {
                // Refused as the parent's folder, though its record names the child: neither moves it.
                Some(owner) => (
                    format!(
                        "a state folder is kept as another project's, but its record names {}; doze moves neither: \
                         look inside and move what is {}'s by hand",
                        o.config, o.config
                    ),
                    vec![format!("kept as the folder of {}", doze_doctor::shown(owner))],
                ),
                None => (
                    format!(
                        "a state folder holds state for {}, under another name; the first doze up there moves it or asks about it",
                        o.config
                    ),
                    Vec::new(),
                ),
            };
            more.insert(0, format!("folder: {}", doze_doctor::shown(&o.dir)));
            more.push(format!("now looked for in {}", doze_doctor::shown(&o.now)));
            Check::new("leftovers: state", State::Warn, said).more(more)
        })
        .collect()
}

/// What a folder that was set aside is, and whether it may go.
fn why_aside(home: &std::path::Path, dir: &std::path::Path) -> String {
    use doze_projects::legacy::Wanted;
    match doze_projects::legacy::wanted(home, dir) {
        None => "a folder was set aside when an old state folder was moved in its place: safe to delete once checked".into(),
        Some(Wanted::HalfWay(plan)) => format!(
            "doze was stopped while it moved data, and a folder that was set aside is part of that: do not delete it. doze up {} in {} goes on",
            plan.kind.flag(),
            doze_doctor::shown(plan.project())
        ),
        Some(Wanted::ToGiveBack(project)) => format!(
            "a folder keeps what the project in {} had before it took over the data of another folder: doze up --give-data-back there puts it back. Delete it only when nobody wants that any more",
            doze_doctor::shown(&project)
        ),
        Some(Wanted::Holds(blocks)) => format!(
            "a folder that was set aside has data of {} in it that is nowhere else: look at it before you delete it",
            crate::cmd::backup::listed(&blocks)
        ),
    }
}

/// Folders adoption set aside rather than delete (what a new state folder held before an old one was moved there):
/// said, look only, for the person to check and delete.
fn set_aside(home: &std::path::Path) -> Vec<Check> {
    doze_projects::legacy::set_aside(home)
        .into_iter()
        .map(|a| {
            Check::new("leftovers: set aside", State::Warn, why_aside(home, &a.dir)).more(vec![
                format!("folder: {}", doze_doctor::shown(&a.dir)),
                format!("set aside on {}", a.when),
            ])
        })
        .collect()
}

/// Whether the containers engine answers, for a project whose doze.hcl has a container: without it that container cannot
/// start, and nothing else here would say so. Its fix is in the sentence: `doctor --fix` does not install an engine.
#[cfg(unix)]
fn engine(ctx: &Ctx<'_>, mode: &Mode, p: &project::Project) -> Option<Check> {
    let shape = crate::config::shape_of(ctx, mode, p).ok()?;
    let mut runs = shape.instances.iter().filter(|i| i.enabled);
    runs.find(|i| i.container().is_some() || i.shared().is_some())?;
    Some(match crate::cmd::containers::engine_answers(ctx) {
        Ok(()) => Check::new("containers engine", State::Ok, "answers"),
        Err(why) => Check::new("containers engine", State::Fail, why.line()),
    })
}

/// No containers run here.
#[cfg(not(unix))]
fn engine(_ctx: &Ctx<'_>, _mode: &Mode, _p: &project::Project) -> Option<Check> {
    None
}

/// The containers whose first start was not finished, in the words a start of them is refused with.
fn first_starts(cfg: &doze_config::Config) -> Option<Check> {
    let all = doze_daemon::container::unfinished_noted(cfg);
    let names: Vec<String> = all.iter().map(|u| u.block().to_owned()).collect();
    let more = all.iter().flat_map(|u| [u.happened(), u.there(), u.ways()]);
    let what = format!("not finished: {}", names.join(", "));
    (!all.is_empty()).then(|| Check::new("first starts", State::Warn, what).more(more.collect()))
}

/// Whether this stack's daemon answers ([`daemon_runs`]), and which first starts were not finished.
fn daemon(ctx: &Ctx<'_>, mode: &Mode, p: &project::Project) -> Vec<Check> {
    let shape = crate::config::shape_of(ctx, mode, p).ok();
    let mut all = daemon_runs(ctx, p, shape.as_ref());
    all.extend(shape.as_ref().and_then(first_starts));
    all
}

/// Whether this stack's daemon answers on its socket (stopped is fine: it starts on first use), and while it runs what
/// its services say is wrong ([`services`]).
fn daemon_runs(
    ctx: &Ctx<'_>,
    p: &project::Project,
    shape: Option<&doze_config::Config>,
) -> Vec<Check> {
    let key = crate::stack::key_of(ctx, p, shape);
    let client = doze_control::Client::socket(key.socket())
        .named("cli")
        .with_timeout(Some(std::time::Duration::from_secs(2)));
    match client.dial() {
        Ok(conn) => {
            let mut out = vec![Check::new("daemon", State::Ok, "running")];
            out.extend(conn.snapshot().ok().map(|s| services(&s.instances)));
            out
        }
        Err(doze_control::Error::Connect(_)) => vec![Check::new(
            "daemon",
            State::Ok,
            "stopped (starts automatically on first use)",
        )],
        Err(e) => vec![Check::new(
            "daemon",
            State::Fail,
            format!("something answers on its socket and cannot be talked to: {e}"),
        )],
    }
}

/// The daemon of the containers projects share, when it is an older doze's: what was mended since is not in it.
fn shared_daemon(home: &std::path::Path) -> Option<Check> {
    let old = crate::shared::older(home)?;
    Some(Check::new("shared containers", State::Warn, old.text).more(vec![old.detail]))
}

/// What the stack's running services say is wrong (module health, from the daemon's snapshot): read-only, one line for
/// the stack, each condition under it. A warning, never a failure: doctor fixes this machine, and a service's fix is
/// its own (the app offers it, or the instance's actions).
fn services(instances: &[doze_control::InstanceView]) -> Check {
    let said: Vec<(&str, &doze_control::CheckView)> = instances
        .iter()
        .flat_map(|i| i.checks.iter().map(move |c| (i.name.as_str(), c)))
        .collect();
    if said.is_empty() {
        return Check::new("services", State::Ok, "nothing reported wrong");
    }
    let mut bad: Vec<&str> = said
        .iter()
        .filter(|(_, c)| c.status == "bad")
        .map(|(n, _)| *n)
        .collect();
    bad.dedup();
    let detail = if bad.is_empty() {
        let n = said.len();
        format!(
            "{n} warning{} reported; nothing failing",
            if n == 1 { "" } else { "s" }
        )
    } else {
        format!("not well: {}", bad.join(", "))
    };
    let more = said
        .iter()
        .map(|(n, c)| format!("{n}: {} ({})", c.name, c.status))
        .collect();
    Check::new("services", State::Warn, detail).more(more)
}

fn home(ctx: &Ctx<'_>) -> Check {
    let h = &ctx.home;
    match std::fs::metadata(h) {
        Ok(m) if m.is_dir() && !m.permissions().readonly() => {
            Check::new("home", State::Ok, doze_doctor::shown(h))
        }
        Ok(_) => Check::new(
            "home",
            State::Fail,
            format!(
                "{} is not a directory doze can write to",
                doze_doctor::shown(h)
            ),
        ),
        Err(_) => Check::new(
            "home",
            State::Ok,
            format!("{} (made on first use)", doze_doctor::shown(h)),
        ),
    }
}

fn config(found: Option<&project::Project>) -> Vec<Check> {
    let Some(p) = found else {
        return vec![Check::new(
            "config",
            State::Ok,
            "no doze.hcl here or in any parent: checking the machine only",
        )];
    };
    let mut out = vec![Check::new(
        "config",
        State::Ok,
        format!(
            "{} found (doze lint checks what is in it)",
            doze_doctor::shown(&p.config)
        ),
    )];
    let lock = match std::fs::read_to_string(p.lock()) {
        Err(_) => Check::new("doze.lock", State::Ok, "none yet (doze up writes it)"),
        Ok(text) => match lock::parse(&text).map(super::modules::in_use) {
            Ok(l) => Check::new(
                "doze.lock",
                State::Ok,
                match l.modules.len() {
                    1 => "1 module pinned".to_string(),
                    n => format!("{n} modules pinned"),
                },
            ),
            Err(e) => Check::new(
                "doze.lock",
                State::Fail,
                format!("can't be read: {} (doze modules says where)", e.message),
            ),
        },
    };
    out.push(lock);
    out
}

/// Every registry host, and whether the one that answers serves the key built into this doze.
fn registry(ctx: &Ctx<'_>) -> Check {
    let check = |state, detail| Check::new("registry", state, detail);
    match ctx.registry.get("doze/keys.json") {
        Err(FetchError::Unreachable(why)) => check(
            State::Fail,
            format!(
                "can't be reached: {} · modules this machine has keep working",
                FetchError::Unreachable(why).reasons()
            ),
        ),
        Err(e @ FetchError::Missing { .. }) => check(
            State::Fail,
            format!("answers, but serves no key ({})", e.reasons()),
        ),
        Ok(got) => {
            let key = serde_json::from_slice::<serde_json::Value>(&got.body)
                .ok()
                .and_then(|v| {
                    v.get("key")
                        .and_then(|k| k.as_str())
                        .and_then(signed::parse_key)
                });
            if key != Some(ctx.registry.key) {
                return check(
                    State::Fail,
                    format!(
                        "{} serves a key other than the one built into this doze",
                        got.from
                    ),
                );
            }
            let skipped: Vec<String> = got
                .skipped
                .iter()
                .map(|(b, w)| format!("{b}: {w}"))
                .collect();
            if skipped.is_empty() {
                check(
                    State::Ok,
                    format!("{} answers with the key built into this doze", got.from),
                )
            } else {
                check(
                    State::Warn,
                    format!(
                        "{}; {} answers with the key built into this doze",
                        skipped.join("; "),
                        got.from
                    ),
                )
            }
        }
    }
}

impl Report {
    /// One line a check, the names in one column as wide as the longest (at least 11); a multi-line detail continues
    /// under its first line.
    pub(crate) fn human(&self, p: Paint) -> String {
        let width = self
            .checks
            .iter()
            .map(|c| c.name.chars().count() + 2)
            .max()
            .unwrap_or(0)
            .max(11);
        let mut out = String::new();
        self.rows(p, width, &mut out);
        out.push_str(&self.summary());
        out
    }

    /// A last line when nothing failed and something wants a look, so a run that ends in warnings never reads as
    /// all clear; nothing otherwise (a failure says its own, as the run's problem).
    fn summary(&self) -> String {
        let count = |s: State| self.checks.iter().filter(|c| c.state == s).count();
        let look = self
            .checks
            .iter()
            .filter(|c| c.state == State::Warn && c.fix.is_some())
            .count();
        if count(State::Fail) > 0 || look == 0 {
            return String::new();
        }
        format!(
            "\n  nothing failed; {look} thing{} {} a look: {} puts {} right (one password)\n",
            if look == 1 { "" } else { "s" },
            if look == 1 { "wants" } else { "want" },
            doze_doctor::FIX_HTTPS,
            if look == 1 { "it" } else { "them" },
        )
    }

    fn rows(&self, p: Paint, width: usize, out: &mut String) {
        for c in &self.checks {
            let mark = match c.state {
                State::Ok => p.ok("✓"),
                State::Warn => p.warn("!"),
                State::Fail => p.fail("✗"),
                State::NotChecked => p.dim("·"),
            };
            let mut lines = c.detail.lines();
            let first = lines.next().unwrap_or_default();
            out.push_str(&format!("  {mark}  {}{first}\n", pad(&c.name, width)));
            for l in lines {
                out.push_str(&format!("     {}{l}\n", " ".repeat(width)));
            }
            // A row that wants a look: its details, dim, then what puts it right, unless its words already name it. The
            // command is the one the app shows for the same row.
            if c.state == State::Ok {
                continue;
            }
            for l in &c.more {
                out.push_str(&format!("     {}{}\n", " ".repeat(width), p.dim(l)));
            }
            if let Some(f) = c.fix.as_ref().filter(|f| !c.detail.contains(f.as_str())) {
                let all = doze_doctor::FIX_HTTPS;
                let line = if f == all {
                    format!("→ {all} (one password, everything at once)")
                } else {
                    format!("→ {f}, or {all} for everything at once (one password)")
                };
                out.push_str(&format!("     {}{line}\n", " ".repeat(width)));
            }
        }
    }
}

#[cfg(test)]
#[path = "doctor_shell_tests.rs"]
mod shell_tests;

#[cfg(test)]
#[path = "doctor_services_tests.rs"]
mod services_tests;
