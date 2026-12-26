//! One privileged moment heals everything machine-level doze can see (owner, 2026-12-09): every command that asks for
//! the password plans the whole repair ([`doze_doctor::repair::plan`]: the names and their helpers, https for them, a
//! stack's domains, earlier certificates whose key is gone), shows it with `--dry-run`, runs it under one prompt and
//! says how each part came out ([`doze_doctor::heal`]). `doze doctor --fix` and `doze dns-setup` are that repair;
//! `doze trust` adds its own part to it ([`rest`]); `doze trust --forget` checks what it was asked to remove, then runs
//! it.

use crate::cmd::setup::Ran;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::machine;
use crate::output::{Mode, Outcome};
use crate::view::View;
use doze_doctor::Machine;
use doze_doctor::repair::{self, Kind, Repair};
use doze_names::setup::Plan;
use doze_names::setup::forget::{Chosen, MIN_PREFIX, choose};

/// The rest of the repair beside `doze trust`'s own part (the stack's domains): the names, https for them unless the
/// trust part trusts the authority already (`trusts_ca`), and earlier certificates; prepared to run unless `dry_run`.
pub(crate) fn rest(m: &Machine, trusts_ca: bool, dry_run: bool) -> Result<Repair, Diagnostic> {
    let mut r = repair::plan(m, None);
    r.parts
        .retain(|p| p.kind != Kind::Domains && !(trusts_ca && p.kind == Kind::Https));
    if !dry_run {
        r.prepare(m).map_err(|e| machine::failed(&e))?;
    }
    Ok(r)
}

/// After the run: the rest put in step (the files written for it gone, the network daemon waited for), and how each
/// of its parts came out.
pub(crate) fn rest_after(
    ctx: &Ctx<'_>,
    r: &mut Repair,
    m: &Machine,
) -> Result<Vec<String>, Diagnostic> {
    r.after(m, ctx.host.settle())
        .map_err(|e| machine::failed(&e))?;
    Ok(rest_said(r, m, true))
}

/// `own` and the rest's parts as one script under one prompt.
pub(crate) fn with_rest(own: Option<Plan>, rest: &Repair) -> Option<Plan> {
    repair::combine(own.iter().chain(rest.parts.iter().map(|p| &p.plan)))
}

/// The rest's lines after a run: how each of its parts came out.
pub(crate) fn rest_said(r: &Repair, m: &Machine, ran: bool) -> Vec<String> {
    doze_doctor::heal::report(r, m, &[], ran)
        .iter()
        .map(doze_doctor::heal::Item::line)
        .collect()
}

/// `doze trust --forget <sha256>`: refuses what doze never removes (a root a home here uses, a certificate doze did
/// not make, a prefix that names more than one), then runs the whole repair, which removes every earlier certificate
/// with whatever else is pending, under one prompt.
pub(crate) fn forget(ctx: &mut Ctx<'_>, mode: &Mode, asked: &str, dry_run: bool) -> Outcome {
    let m = machine::machine(ctx);
    let unread = |why: doze_doctor::Unread| {
        Diagnostic::new(
            ids::HOME_UNUSABLE,
            format!("{why}. Without it doze cannot tell whether that certificate is in use"),
        )
        .note("nothing was removed")
    };
    let orphans = doze_doctor::https::orphans(&m).map_err(unread)?;
    let live = m.live_roots().map_err(unread)?;
    let lookalikes = doze_names::trust_store::lookalike_roots();
    let first = match choose(asked, &orphans, &live, &lookalikes) {
        Chosen::These(o) => o.first().map_or_else(String::new, |o| {
            format!(
                "› the earlier certificate {}, valid from {}, is removed with the rest of the repair",
                o.common_name, o.valid_from
            )
        }),
        Chosen::Gone => "› no earlier doze certificate with that fingerprint is trusted here: nothing of it to remove"
            .to_owned(),
        refused => return Err(refusal(&refused, asked)),
    };
    let mut done = crate::cmd::setup::fix_on(ctx, mode, &m, dry_run)?;
    if let View::Ran(Ran { said, .. }) = &mut done.view {
        said.insert(0, first);
    }
    Ok(done)
}

fn refusal(c: &Chosen, asked: &str) -> Diagnostic {
    match c {
        Chosen::InUse => Diagnostic::new(
            ids::USAGE,
            format!(
                "{asked} is a certificate a doze home on this machine uses: doze never removes it"
            ),
        )
        .fix("doze trust --rotate replaces the one in use"),
        Chosen::NotDoze => Diagnostic::new(
            ids::USAGE,
            format!("{asked} is not a certificate doze made: doze leaves it alone"),
        )
        .fix("Keychain Access › System can remove it, if it is yours to remove"),
        Chosen::Ambiguous(n) => Diagnostic::new(
            ids::USAGE,
            format!("{n} earlier certificates start with {asked}: give the whole SHA-256"),
        )
        .fix("doze doctor -v lists each one's SHA-256; doze doctor --fix removes them all"),
        _ => Diagnostic::new(
            ids::USAGE,
            format!(
                "--forget takes a certificate's SHA-256 in hex (at least {MIN_PREFIX} characters)"
            ),
        )
        .fix("doze doctor -v lists each earlier certificate's SHA-256"),
    }
}
