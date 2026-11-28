//! `doze trust`: the one-time, one-prompt setup for a stack's own domains (Go `cmd/doze/trust.go`). Each declared
//! domain is routed to doze's resolver and, when the doze authority serves it, the authority is trusted here; routes
//! no stack declares any more go in the same prompt. `--check` looks without changing anything (with no domain, at
//! https for the stack's names), `--remove` undoes this stack's routes (the authority stays while the zone is on: it
//! serves the .doze names; with the zone off it goes with the last stack), `--rotate` makes a new authority and
//! trusts it, domains or not.
//!
//! The stack's domains are what its daemon recorded when it last came up (`doze_doctor::domains`), until the Rust core
//! reads doze.hcl itself.

use crate::cli::setup::Trust;
use crate::cmd::doctor::Report;
use crate::cmd::setup::{Ran, Script, run_then};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::machine;
use crate::output::{Done, Mode, Outcome};
use crate::view::View;
use doze_doctor::domains::{Authority, StackDomains, request};
use doze_doctor::{Check, State};
use doze_names::ca::{Ca, ca_dir};
use doze_names::domains::wildcard;
use doze_names::routes::Routes;
use doze_names::setup::trust::{TrustRequest, trust_plan, trust_status, untrust_plan};
use std::path::Path;

/// Flags that do not go together.
fn flags(a: &Trust) -> Result<(), Diagnostic> {
    if a.rotate && a.remove {
        return Err(
            Diagnostic::new(ids::USAGE, "--rotate and --remove do not go together")
                .fix("doze trust --help"),
        );
    }
    if a.rotate && (a.check || a.dry_run) {
        // A rotation makes a new authority at once: a look or a dry run must change nothing.
        return Err(Diagnostic::new(
            ids::USAGE,
            "--rotate makes a new authority, so it does not go with --check or --dry-run",
        )
        .fix("doze trust --check, then doze trust --rotate"));
    }
    Ok(())
}

/// `doze trust`.
pub(crate) fn run_trust(ctx: &mut Ctx<'_>, mode: &Mode, a: &Trust) -> Outcome {
    flags(a)?;
    let project = crate::cmd::modules::find(ctx, mode)?;
    let m = machine::machine(ctx);
    let home = m.home().to_path_buf();
    let stack = StackDomains::recorded(&home, &project.dir);
    if stack.domains.is_empty()
        && let Some(done) = without_domains(&m, a)
    {
        return Ok(done);
    }
    let mut said = Vec::new();
    let auth = authority(&home, a.rotate, &mut said)?;
    if a.remove {
        let req = request(&home, &stack, auth.ca);
        // With the zone on, the authority serves every .doze name over https: it stays when the last domain goes.
        return remove(
            ctx,
            &home,
            &stack,
            req,
            (m.setup.os, a.dry_run, !m.zone_off),
        );
    }
    // The authority is trusted only when a domain is served from it (Go `usesDozeCA`), or when it was just made.
    let used = a.rotate || doze_doctor::domains::uses_doze_ca(&home, &stack) == Some(true);
    let mut req = request(&home, &stack, auth.ca.filter(|_| used));
    if a.check {
        return Ok(check(&req, auth.broken.as_deref()));
    }
    if let Some(why) = &auth.broken {
        return Err(Diagnostic::new(
            ids::SETUP_FAILED,
            format!("the certificate authority cannot be used: {why}"),
        )
        .fix(doze_doctor::FIX_ROTATE));
    }
    let (plan, foreign) = trust_plan(m.setup.os, &req);
    said.extend(
        foreign
            .iter()
            .map(|d| format!("✗ route {d} · another program routes it; doze leaves it alone")),
    );
    if a.dry_run {
        return Ok(Done::ok(View::Script(Script {
            applies_with: "doze trust".into(),
            plan,
        })));
    }
    let mut trusted_as_you = false;
    match plan {
        None => said.push("✓ already set up — nothing to do".into()),
        Some(plan) => {
            run_then(ctx, &plan, || drop(settle(&home, &mut req)))?;
            trusted_as_you = wait_for_trust(ctx, &plan, &req);
            settle(&home, &mut req).map_err(|e| machine::failed(&e))?;
            said.extend(resolved(ctx, &home, &stack.domains, &plan.script));
        }
    }
    req.prune.clear();
    said.extend(after_lines(&stack.domains, a.rotate));
    let checks = steps(&req);
    let problem = still_missing(&checks, &req, trusted_as_you);
    Ok(Done {
        view: View::Ran(Ran { said, checks }),
        problem,
    })
}

/// macOS answers for a trust set as the person a moment late (with --rotate too): asked again before the rotated-out
/// roots are judged and before the checks. Whether the plan trusted as the person.
fn wait_for_trust(ctx: &Ctx<'_>, plan: &doze_names::setup::Plan, req: &TrustRequest) -> bool {
    let Some(ca) = req.ca.as_ref().filter(|_| !plan.as_user.trim().is_empty()) else {
        return false;
    };
    let wait = ctx
        .host
        .settle()
        .min(doze_names::setup::trust::TRUST_SETTLE);
    doze_names::trust_store::settle_trusted(ca, wait);
    true
}

/// A tick only for what is in place: a script that ran and left a part missing is said, not passed over; a trust that
/// ran as the person and did not take says so, with the check doze makes.
fn still_missing(checks: &[Check], req: &TrustRequest, trusted_as_you: bool) -> Option<Diagnostic> {
    checks.iter().find(|c| c.state == State::Fail).map(|c| {
        let why = match req.ca.as_ref() {
            Some(ca) if trusted_as_you && c.name == "certificate authority" => {
                doze_doctor::repair::trust_not_taken(ca)
            }
            _ => format!("{} is still not in place", c.name),
        };
        Diagnostic::new(ids::SETUP_FAILED, format!("the script ran, but {why}"))
    })
}

/// A stack with no domain recorded: `--check` says how https stands for its .doze names (the authority still serves
/// them), a plain run says where things are set up; `None` for `--rotate` and `--remove`, which work without a
/// domain (the new authority is trusted in the same prompt; the zone's authority stays).
fn without_domains(m: &doze_doctor::Machine, a: &Trust) -> Option<Done> {
    if a.check {
        let checks: Vec<Check> = doze_doctor::https::check(m).into_iter().collect();
        let problem = checks.iter().find(|c| c.state == State::Fail).map(|c| {
            machine::missing(
                "https:// for the names is",
                c.fix.as_deref().unwrap_or(doze_doctor::FIX_HTTPS),
            )
        });
        return Some(Done {
            view: View::Doctor(Report::new(checks)),
            problem,
        });
    }
    if a.remove || a.rotate {
        return None;
    }
    Some(Done::ok(View::Ran(Ran {
        said: vec![
            "no domains recorded for this stack: its daemon records the ones doze.hcl declares when the stack \
             comes up (doze up), then doze trust sets them up"
                .into(),
            format!(
                "https:// for its .doze names needs no domain: {} sets it up with the names (one password)",
                doze_doctor::FIX_HTTPS
            ),
        ],
        checks: Vec::new(),
    })))
}

/// What a person reads after the run: where each domain answers, and what a rotation means for running processes.
fn after_lines(domains: &[String], rotated: bool) -> Vec<String> {
    let mut out: Vec<String> = domains
        .iter()
        .map(|d| {
            let any = if wildcard(d) { "  any subdomain," } else { " " };
            format!("✓ https://{d}{any} once the stack is up")
        })
        .collect();
    if rotated {
        out.push(
            "› processes already running trust the old authority: restart the stack to have them read the new one"
                .into(),
        );
    }
    out
}

/// The authority to trust: a new one with `--rotate` (whatever state the old one is in), else the one there is. Only
/// the daemon makes one; trust looks.
fn authority(home: &Path, rotate: bool, said: &mut Vec<String>) -> Result<Authority, Diagnostic> {
    if !rotate {
        return Ok(Authority::probe(home));
    }
    let ca = Ca::rotate(&ca_dir(home)).map_err(|e| machine::failed(&e))?;
    said.push(format!("✓ new certificate authority {}", ca.common_name()));
    if let Err(e) = ca.bundle() {
        said.push(format!("  the trust bundle could not be rewritten: {e}"));
    }
    Ok(Authority {
        ca: Some(ca),
        broken: None,
    })
}

/// After the script: stale routes that are gone leave the record, rotated-out authorities no longer trusted are
/// forgotten (what `doze_names`' own trust does after its run).
fn settle(home: &Path, req: &mut TrustRequest) -> Result<(), doze_names::Error> {
    let routes = Routes::open(home);
    for d in req
        .prune
        .iter()
        .filter(|d| !doze_names::trust_store::domain_routed(d).0)
    {
        routes.removed(d)?;
    }
    if let Some(ca) = &mut req.ca {
        ca.forget_untrusted_previous()?;
    }
    Ok(())
}

/// After a script that wrote routes, as the person (no second prompt), within the host's settle budget (about 6 s):
/// first, whether the system has taken up each route `script` wrote (macOS: `scutil --dns` lists it), for up to
/// [`LISTED_BUDGET`](doze_names::settle::LISTED_BUDGET); then whether it answers the routed domains a live stack
/// serves, timed from each route's write. A route the listing still lacks is said, with the one command that has
/// macOS read it. Nothing is waited for a stack that is down: its domains are the internet's until it comes up.
pub(crate) fn resolved(
    ctx: &Ctx<'_>,
    home: &Path,
    domains: &[String],
    script: &str,
) -> Vec<String> {
    use doze_names::settle::{
        EVERY, LISTED_BUDGET, served_domains, system_resolves, unlisted_line, wait_listed,
        wait_routed,
    };
    let budget = ctx.host.settle();
    let start = std::time::Instant::now();
    let mut said = Vec::new();
    let written = doze_names::setup::routes_written(script);
    if !written.is_empty() {
        let unlisted = wait_listed(
            &written,
            (
                LISTED_BUDGET.min(budget),
                std::time::Duration::from_millis(100),
            ),
            &|| ctx.host.dns_listed(),
        );
        if !unlisted.is_empty() {
            said.push(unlisted_line(&unlisted));
        }
    }
    let served = served_domains(&doze_names::Registry::open(home, "doze trust"), domains);
    said.extend(wait_routed(
        &served,
        (budget.saturating_sub(start.elapsed()), EVERY),
        &system_resolves,
        &doze_names::trust_store::route_written,
    ));
    said
}

fn steps(req: &TrustRequest) -> Vec<Check> {
    trust_status(req)
        .into_iter()
        .map(|s| Check::step(s.name, s.done, s.detail).fix(doze_doctor::FIX_DOMAINS))
        .collect()
}

/// `--check`: each part, and the command that sets up what is missing.
fn check(req: &TrustRequest, broken: Option<&str>) -> Done {
    let mut checks = steps(req);
    if let Some(why) = broken {
        checks.push(Check::step("certificate authority", false, why).fix(doze_doctor::FIX_ROTATE));
    }
    let ok = checks.iter().all(|c| c.state != State::Fail);
    let fix = if broken.is_some() {
        doze_doctor::FIX_ROTATE
    } else {
        doze_doctor::FIX_DOMAINS
    };
    Done {
        view: View::Doctor(Report::new(checks)),
        problem: (!ok).then(|| machine::missing("the domains are", fix)),
    }
}

/// `--remove`: this stack's routes go unless another stack still declares the domain; the authority's trust and files
/// go with the last stack when the .doze names are off (they serve https from it otherwise, and it stays, said so). Only
/// this home's roots, by fingerprint: never another home's. With `--dry-run` nothing is changed.
fn remove(
    ctx: &mut Ctx<'_>,
    home: &Path,
    stack: &StackDomains,
    mut req: TrustRequest,
    (os, dry_run, keep_ca): (doze_names::setup::Os, bool, bool),
) -> Outcome {
    let routes = Routes::open(home);
    let others = |d: &String| routes.claimants(d).iter().any(|c| *c != stack.dir);
    req.domains = stack
        .domains
        .iter()
        .filter(|d| !others(d))
        .cloned()
        .collect();
    req.prune = Vec::new();
    let elsewhere = routes.recorded().iter().any(others);
    let last = !elsewhere && !keep_ca;
    if !last {
        req.ca = None; // another stack still serves a domain from it, or the .doze names do
    }
    let plan = untrust_plan(os, &req);
    if dry_run {
        return Ok(Done::ok(View::Script(Script {
            applies_with: "doze trust --remove".into(),
            plan,
        })));
    }
    // The record forgets this stack only once its routes are gone: a cancelled prompt leaves both as they were. So does
    // a cancelled macOS dialog: a removal's dialog comes before root's part, which then does not run (a removal has no
    // part for the person after root's, so nothing of it ran that would need forgetting).
    let forget = || {
        routes
            .forget_project(&stack.dir)
            .map_err(|e| machine::failed(&e))
    };
    let mut said = Vec::new();
    match plan {
        None => {
            forget()?;
            said.push("nothing to remove".into());
        }
        Some(plan) => {
            let routes_gone = || -> Result<(), Diagnostic> {
                forget()?;
                for d in &req.domains {
                    routes.removed(d).map_err(|e| machine::failed(&e))?;
                }
                Ok(())
            };
            // Should a plan ever carry a part for the person after root's, a cancel there still settles the record.
            run_then(ctx, &plan, || drop(routes_gone()))?;
            routes_gone()?;
            said.push("✓ removed".into());
        }
    }
    if last && doze_names::ca::root_file(&ca_dir(home)).exists() {
        doze_names::ca_history::remove_keeping_history(&ca_dir(home), "trust --remove").map_err(
            |e| {
                Diagnostic::new(
                    ids::SETUP_FAILED,
                    format!("the authority's files could not be removed: {e}"),
                )
            },
        )?;
        said.push("✓ the certificate authority's files are gone".into());
    } else if !elsewhere && doze_names::ca::root_file(&ca_dir(home)).exists() {
        said.push(
            "› the certificate authority stays: it serves the .doze names over https (doze dns-setup --uninstall removes it)"
                .into(),
        );
    }
    Ok(Done::ok(View::Ran(Ran {
        said,
        checks: Vec::new(),
    })))
}
