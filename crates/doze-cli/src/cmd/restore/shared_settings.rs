//! `doze restore --change-shared`: a shared container has the settings of doze.hcl before the data goes into it, for the
//! other projects that use it too. `doze up --change-shared` would start the new program on the old data first.
//!
//! Nothing that uses it may run, for whoever connects to it between the two starts the one on the data of the other.

use super::Wanted;
use crate::cli::data::Restore;
use crate::cmd::backup::{Block, listed};
use crate::cmd::shares::{self, Agreed};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::notice::Notices;
use crate::output::Mode;
use doze_config::Config;
use doze_daemon::shares::Yes;
use std::path::Path;

/// The shared containers among them whose settings may be changed.
fn shared(w: &Wanted) -> Vec<&Block> {
    let all = w.blocks.all.iter();
    all.filter(|b| !b.shared.is_empty()).collect()
}

/// Refused while another project that uses one of them runs, or something of this one that does is awake. That this one's
/// daemon runs says nothing: to look at the data starts it, and it wakes nothing.
pub(super) fn all_down(ctx: &Ctx<'_>, w: &Wanted, a: &Restore) -> Result<(), Diagnostic> {
    let all = shared(w);
    if !a.change_shared || all.is_empty() {
        return Ok(());
    }
    let up: Vec<_> = doze_projects::running(&ctx.home)
        .into_iter()
        .filter_map(|r| doze_projects::load(r.key.dir()).ok().flatten())
        .collect();
    let is_up = |dir: &str| {
        let of = |p: &doze_projects::Project| Path::new(&p.config).parent() == Some(Path::new(dir));
        up.iter().any(of)
    };
    let mut who: Vec<String> = Vec::new();
    let here = |b: &&Block| b.sleeps_all().iter().any(|n| *n != b.shared);
    who.extend(all.iter().any(here).then(|| w.blocks.stack.clone()));
    let others = all.iter().flat_map(|b| &b.data.used_by);
    let others = others.filter(|p| Path::new(&p.dir) != w.blocks.project && is_up(&p.dir));
    who.extend(others.map(|p| p.name.clone()));
    let who = crate::stack::unique(&who);
    if who.is_empty() {
        return Ok(());
    }
    let what = "--change-shared needs every project that uses the shared container to be down";
    Err(Diagnostic::new(ids::DAEMON_REFUSED, what)
        .note(format!("running: {}. Nothing was changed", listed(&who)))
        .fix(format!(
            "doze down in {}, then {}",
            listed(&who),
            super::typed(a)
        )))
}

/// `pg becomes postgres:18 for market too`, of each that others use.
pub(super) fn said(w: &Wanted, a: &Restore, cfg: &Config) -> Vec<String> {
    let becomes = |b: &&Block| {
        let (is, others) = (
            super::fits::image_of(cfg, &b.name),
            b.others(&w.blocks.project),
        );
        let new = a.change_shared && !others.is_empty() && is != b.data.image;
        new.then(|| format!("{} becomes {is} for {} too", b.shared, listed(&others)))
    };
    shared(w).iter().filter_map(becomes).collect()
}

/// Gives them the settings of `cfg`; the image is fetched before anything changes. What was changed, in words, for when the
/// data then does not follow.
pub(super) fn change(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    notices: &mut Notices,
    cfg: &Config,
    (w, a): (&mut Wanted, &Restore),
) -> Result<Vec<String>, Diagnostic> {
    let names: Vec<String> = shared(w).iter().map(|b| b.name.clone()).collect();
    if !a.change_shared || names.is_empty() {
        return Ok(Vec::new());
    }
    let did = said(w, a, cfg);
    // Only these: another one of the project's keeps its settings until its `doze up`.
    let mut its = cfg.clone();
    its.instances.retain(|i| names.contains(&i.name));
    let yes = Agreed::Change(Yes::Whatever);
    shares::settle(ctx, mode, notices, &its, yes, "nothing was replaced")?;
    let now = w.blocks.again(mode)?;
    for (was, is) in w.blocks.all.iter_mut().zip(now) {
        let want = super::fits::image_of(cfg, &is.name);
        if names.contains(&is.name) && is.data.image != want {
            let what = format!("{} is {} still, and not {want}", is.shared, is.data.image);
            return Err(Diagnostic::new(ids::DAEMON_REFUSED, what).note("nothing was replaced"));
        }
        *was = is;
    }
    Ok(did)
}

/// The settings are changed, and the data was not put there after all.
pub(super) fn not_followed(d: Diagnostic, did: &[String]) -> Diagnostic {
    if did.is_empty() {
        return d;
    }
    let said = did.iter().map(|l| l.replace(" becomes ", " is now "));
    let d = said.fold(d, Diagnostic::note);
    d.note("the old data is of the image before: run the same command again before a `doze up`, or put the old image back in doze.hcl everywhere and then doze up --change-shared")
}
