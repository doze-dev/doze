//! `doze dns-setup` and `doze doctor --fix`: the one-time machine setup for `.doze` names, and the repair of whatever
//! doctor finds missing (the names and this stack's domains) under **one** prompt. The setup is shared with doze-cloud
//! and doze-broker: whichever is installed sets the machine up for all three.
//!
//! The plan is data (`doze_doctor::repair`): `--dry-run` (`--print`, `--print-fix`) shows its script and runs
//! nothing, the run hands that same script to the host (sudo on a terminal, the system's prompt from the app), and
//! `--check` reports each part from the same steps.

use crate::cmd::doctor::Report;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::machine;
use crate::output::{Done, Mode, Outcome};
use crate::paint::Paint;
use crate::project;
use crate::view::View;
use doze_doctor::domains::StackDomains;
use doze_doctor::heal;
use doze_doctor::repair::{self, Kind, Repair};
use doze_doctor::{Check, Machine, State};
use doze_names::setup::{Plan, Shell, pasteable};
use serde::Serialize;

/// The script a privileged command would run, shown instead of run.
#[derive(Debug, Clone)]
pub struct Script {
    pub applies_with: String,
    pub plan: Option<Plan>,
}

impl Script {
    /// Go's `--print`: the purpose as a comment, then something a person can paste.
    pub(crate) fn human(&self) -> String {
        match &self.plan {
            Some(p) => format!("# {}\n{}", p.what, pasteable(p)),
            None => format!("{}\n", nothing(&self.applies_with)),
        }
    }
}

impl Serialize for Script {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Body<'a> {
            dry_run: bool,
            applies_with: &'a str,
            nothing_to_do: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            what: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            shell: Option<&'static str>,
            /// What runs as the person before `script`, where macOS asks in its own dialog (a removal of its trust
            /// settings, while the certificate is still there).
            #[serde(skip_serializing_if = "Option::is_none")]
            as_user_before: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            script: Option<&'a str>,
            /// What runs as the person after `script`, where macOS asks in its own dialog (its trust settings).
            #[serde(skip_serializing_if = "Option::is_none")]
            as_user: Option<&'a str>,
        }
        let p = self.plan.as_ref();
        Body {
            dry_run: true,
            applies_with: &self.applies_with,
            nothing_to_do: p.is_none(),
            what: p.map(|p| p.what.as_str()),
            shell: p.map(|p| match p.shell {
                Shell::Sh => "sh",
                Shell::PowerShell => "powershell",
            }),
            as_user_before: p
                .map(|p| p.as_user_before.as_str())
                .filter(|s| !s.trim().is_empty()),
            script: p.map(|p| p.script.as_str()),
            as_user: p
                .map(|p| p.as_user.as_str())
                .filter(|s| !s.trim().is_empty()),
        }
        .serialize(s)
    }
}

/// What a privileged run did: what it said, then each part as it stands now.
#[derive(Debug, Clone, Serialize)]
pub struct Ran {
    /// Said as a person reads it: no path in a line shows Windows' verbatim prefix.
    #[serde(serialize_with = "shown_lines")]
    pub said: Vec<String>,
    pub checks: Vec<Check>,
}

fn shown_lines<S: serde::Serializer>(said: &[String], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(said.iter().map(|l| doze_os::fs::shown_text(l)))
}

impl Ran {
    pub(crate) fn human(&self, p: Paint) -> String {
        let mut out = String::new();
        for line in &self.said {
            out.push_str(&doze_os::fs::shown_text(line));
            out.push('\n');
        }
        for c in &self.checks {
            let mark = match c.state {
                State::Ok => p.ok("✓"),
                // Works and wants a look: never a tick, which says there is nothing to do.
                State::Warn => p.warn("!"),
                State::Fail => p.fail("✗"),
                State::NotChecked => p.dim("·"),
            };
            out.push_str(&format!("{mark} {} · {}\n", c.name, c.detail));
        }
        out
    }
}

/// `doze dns-setup`.
pub(crate) fn dns_setup(ctx: &mut Ctx<'_>, a: &crate::cli::setup::DnsSetup) -> Outcome {
    let m = machine::machine(ctx);
    if a.check {
        let checks = doze_doctor::names::checks(&m);
        let ok = checks.iter().all(|c| c.state != State::Fail);
        return Ok(Done {
            view: View::Doctor(Report::new(checks)),
            problem: (!ok).then(|| machine::missing(".doze names are", "doze dns-setup")),
        });
    }
    if a.uninstall {
        return uninstall(ctx, &m, a.dry_run);
    }
    if m.zone_off {
        return Err(Diagnostic::new(
            ids::NAMES_OFF,
            "names are switched off (DOZE_ZONE=off), so there is nothing to set up",
        )
        .fix("unset DOZE_ZONE to use .doze names, then run it again"));
    }
    // The app's Fix everything names every stack whose domains want setting up, and its own doze to put on the PATH,
    // so one password does all of it.
    let stacks: Vec<StackDomains> = if a.all_stacks {
        doze_doctor::domains::every(m.home(), None)
    } else {
        a.stack
            .iter()
            .map(|d| StackDomains::recorded(m.home(), d))
            .collect()
    };
    let stacks: Vec<&StackDomains> = stacks.iter().collect();
    let r = repair::plan_with(
        &m,
        &repair::With {
            stacks: stacks.clone(),
            link: a.link_path.as_deref(),
        },
    );
    finish(ctx, &m, r, a.dry_run, "doze dns-setup", &stacks)
}

/// `doze doctor --fix`: the names and every stack's domains doctor reports, in one prompt.
pub(crate) fn fix(ctx: &mut Ctx<'_>, mode: &Mode, dry_run: bool) -> Outcome {
    let m = machine::machine(ctx);
    fix_on(ctx, mode, &m, dry_run)
}

/// [`fix`] of `m`, which was looked at already: what was said of it still holds.
pub(crate) fn fix_on(ctx: &mut Ctx<'_>, mode: &Mode, m: &Machine, dry_run: bool) -> Outcome {
    let here = project::find(&ctx.cwd, mode.config.as_deref()).map(|p| p.dir);
    let every = doze_doctor::domains::every(m.home(), here.as_deref());
    let stacks: Vec<&StackDomains> = every.iter().collect();
    let r = repair::plan_with(
        m,
        &repair::With {
            stacks: stacks.clone(),
            link: None,
        },
    );
    finish(ctx, m, r, dry_run, DOCTOR_FIX, &stacks)
}

/// What `doze doctor --fix` runs under.
const DOCTOR_FIX: &str = "doze doctor --fix";

/// Said when `command` has nothing to run. The doctor looks at more than its `--fix` sets up (the containers engine, a
/// stack's daemon), so that everything is well is not `--fix`'s to say.
fn nothing(command: &str) -> &'static str {
    match command {
        DOCTOR_FIX => {
            "✓ --fix has nothing to do: what doze doctor still marks ✗ says itself what it needs"
        }
        _ => "✓ already set up — nothing to do",
    }
}

/// Whether `doze doctor --fix` would do something about `stacks` on `m`.
pub(crate) fn fixes(m: &Machine, stacks: &[StackDomains]) -> bool {
    let stacks: Vec<&StackDomains> = stacks.iter().collect();
    repair::plan_with(m, &repair::With { stacks, link: None })
        .one()
        .is_some()
}

/// A repair with nothing to run: what was said, "nothing to do" unless a part cannot be repaired (then that is the
/// problem).
fn nothing_to_do(command: &str, mut said: Vec<String>, cannot: Option<Diagnostic>) -> Done {
    if cannot.is_none() {
        said.push(nothing(command).into());
    }
    Done {
        view: View::Ran(Ran {
            said,
            checks: Vec::new(),
        }),
        problem: cannot,
    }
}

/// What is said before the repair runs: routes another program owns, and what cannot be repaired (the first is the
/// run's problem).
fn before(r: &Repair) -> (Vec<String>, Option<Diagnostic>) {
    let mut said: Vec<String> = r
        .foreign
        .iter()
        .map(|d| format!("✗ route {d} · another program routes it; doze leaves it alone"))
        .collect();
    said.extend(r.cannot.iter().map(|w| format!("✗ cannot repair {w}")));
    let cannot = r
        .cannot
        .first()
        .map(|w| Diagnostic::new(ids::SETUP_FAILED, format!("cannot repair {w}")));
    (said, cannot)
}

/// How each part came out, as lines.
fn lines(r: &Repair, m: &Machine, stacks: &[&StackDomains], ran: bool) -> Vec<String> {
    heal::report(r, m, stacks, ran)
        .iter()
        .map(heal::Item::line)
        .collect()
}

/// Shows the repair's script, or runs it and says what stands after.
fn finish(
    ctx: &mut Ctx<'_>,
    m: &Machine,
    mut r: Repair,
    dry_run: bool,
    applies_with: &str,
    stack: &[&StackDomains],
) -> Outcome {
    let (mut said, cannot) = before(&r);
    let Some(plan) = r.one() else {
        if dry_run {
            return Ok(Done::ok(View::Script(Script {
                applies_with: applies_with.into(),
                plan: None,
            })));
        }
        said.extend(lines(&r, m, stack, false));
        return Ok(nothing_to_do(applies_with, said, cannot));
    };
    if dry_run {
        return Ok(Done::ok(View::Script(Script {
            applies_with: applies_with.into(),
            plan: Some(plan),
        })));
    }
    // The authority the script trusts, made first as the person (files under the doze home), and the plan made again
    // for it: the script checks the root's bytes, which a plan made before the root existed cannot.
    r.prepare(m).map_err(|e| machine::failed(&e))?;
    // Planned again, nothing is left to do (the authority just made is trusted already): said, and the plan made before
    // it, which no longer holds, is never run.
    let Some(plan) = r.one() else {
        said.extend(lines(&r, m, stack, false));
        return Ok(nothing_to_do(applies_with, said, cannot));
    };
    run_then(ctx, &plan, || drop(r.after_cancelled(m, ctx.host.settle())))?;
    let still = r
        .after(m, ctx.host.settle())
        .map_err(|e| machine::failed(&e))?;
    // Routes the script wrote (the zone's included): whether the system has taken them up, and answers the stack's
    // domains now (what doze trust says after its run).
    let domains: Vec<String> = if r.parts.iter().any(|p| p.kind == Kind::Domains) {
        stack
            .iter()
            .flat_map(|s| s.domains.iter().cloned())
            .collect()
    } else {
        Vec::new()
    };
    said.extend(crate::cmd::trust::resolved(
        ctx,
        m.home(),
        &domains,
        &plan.script,
    ));
    said.extend(lines(&r, m, stack, true));
    let mut checks = doze_doctor::names::checks(m);
    for s in stack {
        checks.extend(doze_doctor::domains::checks(m, Some(s)));
    }
    // A tick only for what is in place: a part still missing after the script is the run's problem, names or domains.
    let problem = still
        .first()
        .cloned()
        .or_else(|| {
            checks
                .iter()
                .find(|c| c.state == State::Fail)
                .map(|c| format!("{} is still not in place", c.name))
        })
        .map(|why| Diagnostic::new(ids::SETUP_FAILED, format!("setup ran, but {why}")))
        .or(cannot);
    Ok(Done {
        view: View::Ran(Ran { said, checks }),
        problem,
    })
}

#[cfg(test)]
#[path = "shown_tests.rs"]
mod shown_tests;

/// Runs `plan` as root through the host: one prompt. Always the host, even when this process is root already (the
/// real host runs it by its own shell then): a test's recorder must never be bypassed.
pub(crate) fn run(ctx: &Ctx<'_>, plan: &Plan) -> Result<(), Diagnostic> {
    ctx.host
        .privileged(plan, machine::prompt(ctx))
        .map_err(|r| machine::refused(&r, plan))
}

/// [`run`], and when it did not finish after root's part ran (macOS's dialog for the trust, which comes after it, was
/// closed), `after_root` first: what root did is put in step as after a whole run.
pub(crate) fn run_then(
    ctx: &Ctx<'_>,
    plan: &Plan,
    after_root: impl FnOnce(),
) -> Result<(), Diagnostic> {
    ctx.host
        .privileged(plan, machine::prompt(ctx))
        .map_err(|r| {
            if r.after_root() {
                after_root();
            }
            machine::refused(&r, plan)
        })
}

/// `doze dns-setup --uninstall`: the zone's setup, every recorded route, every doze authority's trust and the link that
/// put this doze on the PATH, in one prompt; then the authority's files and the routes record, which are the person's own.
fn uninstall(ctx: &mut Ctx<'_>, m: &Machine, dry_run: bool) -> Outcome {
    let own = ctx.host.exe();
    let plan = doze_doctor::leaving::names(m, own.as_deref()).map_err(|e| machine::failed(&e))?;
    if dry_run {
        return Ok(Done::ok(View::Script(Script {
            applies_with: "doze dns-setup --uninstall".into(),
            plan: Some(plan),
        })));
    }
    run(ctx, &plan)?;
    let kept = doze_doctor::others::forget_files(m, "dns-setup --uninstall");
    let mut said = vec!["✓ removed".to_owned()];
    said.extend(kept.map(|words| format!("! {words}")));
    said.extend(crate::cmd::names_off::lines(m.home()));
    Ok(Done::ok(View::Ran(Ran {
        said,
        checks: Vec::new(),
    })))
}
