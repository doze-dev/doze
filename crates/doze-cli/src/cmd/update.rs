//! `doze update [--dry-run]` and `doze __refresh`, the background check behind the update line and the module copies.
//!
//! The newest doze comes from the state file when it is under a day old, else the registry's signed release file,
//! within the budget (through doze's one HTTP client, `doze_cli::http`). A beta reads the betas' release file beside it and
//! takes the newer of the two; a final release never looks at it. A doze installed by Homebrew is updated by
//! running `brew upgrade doze` (or `doze-beta`, the betas' name there); the app and a download update themselves another way, and the message gives the
//! exact one. Then each running stack is handed over to the new doze ([`super::handover`]: its daemon restarts on the
//! new doze and what was awake wakes again; the services stop for that moment, as keeping them running needs the daemon
//! to pass its listeners on). A stack that could not be moved keeps the old doze, is named
//! with why, and the run exits 11 (no tick for work not done).
//! A development build is left as it is: it says so with its commit, asks the registry nothing and is never told of a
//! release.
//! Exits 0 updated, already the newest or a development build; 1 this install cannot update itself, or brew failed;
//! 10 the newest is not known (the network, or no release file yet); 11 updated, a stack not handed over.

use super::fetch::{self, Prefer};
use crate::cli::setup::Refresh;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::install::Install;
use crate::output::{Done, Outcome};
use crate::paint::Paint;
use crate::plan::{Op, Plan};
use crate::registry::latest::{self, Latest};
use crate::registry::source::Source;
use crate::registry::{FetchError, Wait};
use crate::update::{self, newer};
use crate::view::View;
use doze_module_proto::version;
use serde::Serialize;

/// What `doze update` did.
#[derive(Debug, Serialize)]
pub struct Updated {
    pub from: String,
    /// The newest release; left out for a development build, which is never told of one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub to: String,
    /// A development build, as it is said (`development build · <commit>`): `update` leaves it as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub development: Option<String>,
    /// Homebrew, the app, a download.
    pub through: &'static str,
    /// The install tool ran and succeeded (false: this doze is the newest). Which version it installed is not read back:
    /// `doze version` says.
    pub installed: bool,
    /// What was run, for the words only.
    #[serde(skip)]
    pub command: &'static str,
    /// The stacks that were running when the update started.
    pub running: usize,
    /// Each running stack's hand-over to the new doze. Not in the first `update` result; left out when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stacks: Vec<super::handover::Moved>,
}

/// What a hand-over does to a stack.
const HANDOVER: &str = "each daemon restarts on the new doze and what was awake wakes again (services stop for that moment)";

pub(crate) fn run(ctx: &mut Ctx<'_>, dry_run: bool) -> Outcome {
    let install = Install::of(ctx.host.exe().as_deref());
    let current = ctx.host.version().to_owned();
    let running = doze_projects::shared::stacks_running(&ctx.home).len();
    let mut done = Updated {
        from: current.clone(),
        to: String::new(),
        development: None,
        through: install.name(),
        installed: false,
        command: install.how(),
        running,
        stacks: Vec::new(),
    };
    // A development build is never told a newer release is out, nor replaced by one; nothing is asked.
    if !version::released(&current) {
        let said = crate::ctx::development_build();
        if dry_run {
            let mut plan = Plan::new("doze update");
            plan.unchanged(&format!("doze is a {said}: doze update leaves it as it is"));
            return Ok(Done::ok(View::Plan(plan)));
        }
        done.development = Some(said);
        return Ok(Done::ok(View::Updated(done)));
    }
    let latest = newest(ctx)?;
    if dry_run {
        return Ok(Done::ok(View::Plan(plan(
            &latest, &current, install, running,
        ))));
    }
    done.to = latest.version.clone();
    if !newer(&latest.version, &current) {
        return Ok(Done::ok(View::Updated(done)));
    }
    let Some(package) = install.package() else {
        return Err(Diagnostic::new(
            ids::SELF_UPDATE_UNSUPPORTED,
            format!(
                "doze {} is out; this doze came through {}, which updates it",
                latest.version,
                install.name()
            ),
        )
        .fix(install.how()));
    };
    brew(ctx, package, install.how())?;
    done.installed = true;
    done.command = install.how();
    let problem = hand_over(ctx, &mut done);
    Ok(Done {
        view: View::Updated(done),
        problem,
    })
}

/// Hands the running stacks over to the doze brew installed (the `doze` on the PATH, else this program's path), only
/// when it is this doze (`handover::all` refuses an older one); a diagnostic (exit 11) naming those that keep the old
/// doze.
fn hand_over(ctx: &mut Ctx<'_>, done: &mut Updated) -> Option<Diagnostic> {
    if done.running == 0 {
        return None;
    }
    let path = ctx.var("PATH").unwrap_or_default();
    let Some(exe) =
        doze_os::which::which_in("doze", path.as_ref(), None).or_else(|| ctx.host.daemon_exe())
    else {
        return Some(
            Diagnostic::new(
                ids::NOT_ALL_CHECKED,
                format!(
                    "{} running stack(s) keep doze {}: the new doze is not on the PATH",
                    done.running, done.from
                ),
            )
            .fix("doze down, then doze up, in each one moves it to the new doze"),
        );
    };
    let _ = writeln!(
        ctx.err,
        "handing {} running stack(s) over to the new doze…",
        done.running
    );
    if doze_projects::daemon_pid(&doze_projects::shared::key(&ctx.home)).is_some_and(|p| p.alive) {
        let _ = writeln!(
            ctx.err,
            "the containers that projects share run on; the doze that runs them is the new one from its next start"
        );
    }
    done.stacks = super::handover::all(&ctx.home, &exe);
    let left: Vec<String> = done
        .stacks
        .iter()
        .filter(|m| !m.moved)
        .map(|m| format!("{}: {}", m.stack, m.detail))
        .collect();
    (!left.is_empty()).then(|| {
        Diagnostic::new(
            ids::NOT_ALL_CHECKED,
            format!("{} stack(s) keep doze {}", left.len(), done.from),
        )
        .note(left.join("\n"))
        .fix(
            match left.iter().all(|l| l.contains(super::handover::NOT_CUT)) {
                true => "doze up in each one, when its first start is over",
                false => "doze down, then doze up, in each one moves it to the new doze",
            },
        )
    })
}

/// `brew upgrade` of `package` (`command`, as a person types it), on this terminal.
fn brew(ctx: &mut Ctx<'_>, package: &str, command: &str) -> Result<(), Diagnostic> {
    let path = ctx.var("PATH").unwrap_or_default();
    let Some(brew) = doze_os::which::which_in("brew", path.as_ref(), None) else {
        return Err(Diagnostic::new(
            ids::SELF_UPDATE_UNSUPPORTED,
            "Homebrew's brew is not on the PATH",
        )
        .fix(format!("{command}, wherever brew is")));
    };
    match ctx.host.run(&brew, &["upgrade".into(), package.into()]) {
        Ok(0) => Ok(()),
        Ok(code) => Err(Diagnostic::new(
            ids::UPDATE_FAILED,
            format!("{command} stopped with exit {code}"),
        )
        .fix(format!(
            "its words are above; run {command} yourself to see them again"
        ))),
        Err(e) => Err(
            Diagnostic::new(ids::UPDATE_FAILED, format!("brew could not be run: {e}")).fix(command),
        ),
    }
}

/// `--dry-run`: the version it would install, how, and what happens to the running daemons.
fn plan(latest: &Latest, current: &str, install: Install, running: usize) -> Plan {
    let mut plan = Plan::new("doze update");
    if !newer(&latest.version, current) {
        plan.unchanged(&format!("doze {current} is the newest"));
        return plan;
    }
    let title = format!("doze {current} → {}", latest.version);
    plan.step(
        &title,
        Op::Do,
        format!("install doze {}", latest.version),
        format!("through {}: {}", install.name(), install.how()),
    );
    if running > 0 {
        plan.step(
            &title,
            Op::Do,
            format!("hand {running} running stack(s) over to it"),
            HANDOVER,
        );
    }
    for news in &latest.news {
        plan.step(&title, Op::Add, news.clone(), "");
    }
    plan
}

impl Updated {
    pub(crate) fn human(&self, p: Paint) -> String {
        if self.installed {
            // brew exits 0 when its formula is behind too ("already installed"): what is installed now is not
            // known here, so it is not claimed.
            let mut out = format!(
                "{} {} finished · the newest is {}; doze version says which this is now\n",
                p.ok("✓"),
                self.command,
                self.to
            );
            for m in self.stacks.iter().filter(|m| m.moved) {
                out.push_str(&format!(
                    "{} {} runs on the new doze · {}\n",
                    p.ok("✓"),
                    m.stack,
                    p.dim(&m.detail)
                ));
            }
            out
        } else if let Some(dev) = &self.development {
            format!(
                "{} doze is a {dev}: doze update leaves it as it is\n",
                p.ok("✓")
            )
        } else {
            format!("{} doze {} is the newest\n", p.ok("✓"), self.from)
        }
    }
}

/// The newest doze: the background check's answer if it is fresh, else the registry's release file now.
fn newest(ctx: &mut Ctx<'_>) -> Result<Latest, Diagnostic> {
    let current = ctx.host.version();
    if let Some(l) = update::load(&ctx.home)
        .fresh(ctx.unix_now())
        .filter(|l| for_this(&l.version, current))
    {
        return Ok(l.clone());
    }
    check(ctx, Wait::Long)
}

/// Whether a doze of version `v` is one that `current` may be offered at all: a beta is only for a beta. What a beta
/// found stays in the state file after the final release took its place.
fn for_this(v: &str, current: &str) -> bool {
    version::beta(current) || !version::beta(v)
}

/// The one update check, behind `doze update`, its daily line and the app's About: the registry's release file, read
/// now. What it found, or why it found nothing, is kept in the state file, where the app reads it.
///
/// An older release file has a good signature too, so a host could go back to one to keep a newer doze quiet. The
/// registry never announces an older doze, so what this machine was told of stays the newest.
fn check(ctx: &mut Ctx<'_>, wait: Wait) -> Result<Latest, Diagnostic> {
    let mut state = update::load(&ctx.home);
    let got = read(ctx, wait).map(|l| match state.latest.take() {
        Some(told)
            if version::older(&l.version, &told.version)
                && for_this(&told.version, ctx.host.version()) =>
        {
            told
        }
        _ => l,
    });
    state.attempted_at = ctx.unix_now();
    match &got {
        Ok(l) => {
            state.checked_at = ctx.unix_now();
            state.latest = Some(l.clone());
            state.failed = None;
        }
        Err(d) => state.failed = Some(d.message.clone()),
    }
    let _ = update::save(&ctx.home, &state);
    got
}

/// The newest doze the registry tells this one of. While only betas are out there is no `latest.yaml`, and later a beta may
/// be older than the final release: either file may be missing, and the newer one counts.
fn read(ctx: &mut Ctx<'_>, wait: Wait) -> Result<Latest, Diagnostic> {
    let mut found = release_file(ctx, latest::PATH, wait)?;
    if version::beta(ctx.host.version())
        && let Some(beta) = release_file(ctx, latest::BETA_PATH, wait)?
    {
        found = match found {
            Some(l) if version::older(&beta.version, &l.version) => Some(l),
            _ => Some(beta),
        };
    }
    found.ok_or_else(|| {
        Diagnostic::new(
            ids::LATEST_UNKNOWN,
            "the newest doze is not known: the registry publishes no release file yet",
        )
        .note(format!("the registry has no {}", latest::PATH))
        .fix(format!("see {}", crate::install::RELEASES))
    })
}

/// One release file, believed; `None` when the registry has none.
fn release_file(ctx: &mut Ctx<'_>, path: &str, wait: Wait) -> Result<Option<Latest>, Diagnostic> {
    let got = match ctx.registry.get_within(path, wait) {
        Ok(got) => got,
        Err(FetchError::Missing { .. }) => return Ok(None),
        Err(e) => {
            return Err(Diagnostic::new(
                ids::LATEST_UNKNOWN,
                "the newest doze is not known: the registry can't be reached",
            )
            .note(e.reasons())
            .fix("check the network and run it again"));
        }
    };
    let l = latest::parse(&String::from_utf8_lossy(&got.body), &ctx.registry.key).map_err(|e| {
        Diagnostic::new(
            ids::REGISTRY_UNSIGNED,
            format!("the registry's release file is refused: {}", e.message),
        )
        .fix("do not work around this: report it with doze bug")
    })?;
    Ok(Some(l))
}

/// The detached check (and the app's Check now): silent, bounded by the budget, and only ever writes the doze home.
pub(crate) fn refresh(ctx: &mut Ctx<'_>, r: &Refresh) -> Outcome {
    if r.latest {
        let _ = check(ctx, Wait::Short);
    }
    for m in &r.modules {
        if let Some(src) = Source::parse(m) {
            let _ = fetch::module(ctx, &src, true, Prefer::Network);
        }
    }
    Ok(Done::ok(View::Silent))
}
