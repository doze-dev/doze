//! What doze trust (and dns-setup, doctor --fix) checks as the person after root's script wrote routes: that macOS
//! has taken each up and answers the served domains, with doze's repair helper asked to reload when it has not.

use crate::ctx::Ctx;
use std::path::Path;

/// After a script that wrote routes, as the person (no second prompt), within the host's settle budget (about 6 s):
/// first, whether the system has taken up each route `script` wrote (macOS: `scutil --dns` lists it), for up to
/// [`LISTED_BUDGET`](doze_names::settle::LISTED_BUDGET); then whether it answers the routed domains a live stack
/// serves, timed from each route's write. Either refused, doze's repair helper is asked to have macOS reload
/// (`doze_names::fixd`, rate-limited, no prompt) and the check made again; what that fixed is recorded
/// (`doze_names::fixed`) and said. What is still missing is said, with the one command that fixes it, and on a machine
/// with no helper, how to install it. Nothing is waited for a stack that is down: its domains are the internet's
/// until it comes up.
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
    let listing = (
        LISTED_BUDGET.min(budget),
        std::time::Duration::from_millis(100),
    );
    let mut said = Vec::new();
    let written = doze_names::setup::routes_written(script);
    if !written.is_empty() {
        let unlisted = wait_listed(&written, listing, &|| ctx.host.dns_listed());
        if !unlisted.is_empty() {
            said.extend(reload_then(ctx, home, &unlisted, Took::Listed, &|| {
                let still = wait_listed(&unlisted, listing, &|| ctx.host.dns_listed());
                let lines = if still.is_empty() {
                    Vec::new()
                } else {
                    vec![unlisted_line(&still)]
                };
                (still, lines)
            }));
        }
    }
    let served = served_domains(&doze_names::Registry::open(home, "doze trust"), domains);
    let resolve = |hosts: &[String], budget| {
        wait_routed(
            hosts,
            (budget, EVERY),
            &system_resolves,
            &doze_names::trust_store::route_written,
        )
    };
    let (lines, left) = resolve(&served, budget.saturating_sub(start.elapsed()));
    said.extend(lines.into_iter().filter(|l| !l.starts_with('✗')));
    if !left.is_empty() {
        said.extend(reload_then(ctx, home, &left, Took::Resolved, &|| {
            let (lines, still) = resolve(&left, RETRY.min(budget));
            (
                still,
                lines.into_iter().filter(|l| l.starts_with('✗')).collect(),
            )
        }));
    }
    said
}

/// How long the check is made again after the repair helper reloaded.
const RETRY: std::time::Duration = std::time::Duration::from_secs(2);

/// Which check a reload is for.
#[derive(Debug, Clone, Copy)]
enum Took {
    /// `scutil --dns` lists the route.
    Listed,
    /// The system resolves the name.
    Resolved,
}

/// Asks doze's repair helper to have macOS reload for `names`, then `again` makes the check again: the names still
/// refused, and the lines that say so. A reload that cleared a name is recorded as a repair and said; one held off by
/// the helper's rate limit was made moments ago, so the check is made again all the same. With no helper, the
/// refusal is said with how to install it.
fn reload_then(
    ctx: &Ctx<'_>,
    home: &Path,
    names: &[String],
    took: Took,
    again: &dyn Fn() -> (Vec<String>, Vec<String>),
) -> Vec<String> {
    use doze_names::fixd::Verb;
    use doze_names::fixd_client::{Asked, INSTALL_HINT};
    let asked = ctx.host.fixd(Verb::Reload);
    let at = std::time::Instant::now();
    if !asked.done_or_recent() {
        let (_, mut lines) = again();
        let why = match &asked {
            Asked::NotInstalled if cfg!(target_os = "macos") => format!("› {INSTALL_HINT}"),
            Asked::NotInstalled => String::new(),
            Asked::Refused(r) => format!("› doze's repair helper did not reload: {}", r.said),
            Asked::Failed(e) => format!("› doze's repair helper could not be asked: {e}"),
            Asked::Done(_) => String::new(),
        };
        if !lines.is_empty() && !why.is_empty() {
            lines.push(why);
        }
        return lines;
    }
    let (still, mut lines) = again();
    let cleared: Vec<&str> = names
        .iter()
        .filter(|n| !still.contains(n))
        .map(String::as_str)
        .collect();
    if !cleared.is_empty() && matches!(asked, Asked::Done(_)) {
        let cleared = cleared.join(", ");
        let (what, evidence) = match took {
            Took::Listed => (
                format!("macOS had not taken up the route for {cleared}"),
                format!(
                    "scutil --dns listed it {:.1}s after the reload",
                    at.elapsed().as_secs_f32()
                ),
            ),
            Took::Resolved => (
                format!("the system did not resolve {cleared}"),
                format!(
                    "it resolved {:.1}s after the reload",
                    at.elapsed().as_secs_f32()
                ),
            ),
        };
        let how = "fixd reload: HUP mDNSResponder, flush the caches";
        let fixed = doze_names::fixed::Fixed::now(what, how, evidence);
        let note = match doze_names::fixed::record(home, fixed.clone()) {
            Ok(()) => String::new(),
            Err(e) => format!(" (not recorded: {e})"),
        };
        lines.insert(
            0,
            format!(
                "✓ fixed: {} · {} · {}{note}",
                fixed.what, fixed.how, fixed.evidence
            ),
        );
    }
    lines
}
