//! doze.hcl read whole, offline: what the shape pass finds, and the rest a stack must get right to load (two blocks on
//! one port, an output that does not resolve, a module's arguments and versions as this machine knows them).
//!
//! [`starts`] is the one answer to "would a new daemon of this doze start this file", asked before a running one is
//! stopped to read it: the new one would refuse it, and the stack would be down. `doze up` asks it here
//! ([`crate::cmd::reread::judge`]), with its own `--var`s; `doze lint --to-start` is the same question from outside,
//! put by `doze update` to the new doze ([`crate::cmd::accepts`]) and by the app before it restarts a stack.
//!
//! Not known here: what a module says of its block once it runs, whether a module's build can be had, a certificate's
//! contents, and an address something else holds. The new daemon finds those out as it starts.

use super::Loader;
use super::documented::Documented;
use crate::ctx::Ctx;
use crate::diag::Diagnostic;
use crate::project::Project;
use doze_config::{Config, Kind};
use doze_control::UncheckedView;
use doze_order::Order;

/// doze.hcl, read whole, and what of it could not be checked here.
#[derive(Debug)]
pub(crate) struct Whole {
    pub(crate) config: Config,
    /// Each module type whose arguments this machine has no documentation for, and why.
    pub(crate) unchecked: Vec<UncheckedView>,
    /// A certificate was named, and not read.
    pub(crate) certs_skipped: bool,
}

/// Reads the project's doze.hcl whole; exit 5 with what is wrong in it.
pub(crate) fn read(ctx: &Ctx<'_>, loader: &Loader, project: &Project) -> Result<Whole, Diagnostic> {
    let types = module_types(&loader.shape(project)?);
    if types.is_empty() {
        // Nothing is left for a module to say: the daemon's own load, warnings and all.
        let (config, certs_skipped) = loader.full_without_modules(project)?;
        return Ok(Whole {
            config,
            unchecked: Vec::new(),
            certs_skipped,
        });
    }
    let (docs, unchecked) = Documented::read(ctx, project, &types);
    let config = loader.shape_with(project, &docs)?;
    loader.stack_name(&config)?;
    loader.ports(&config, &docs)?;
    loader.certificates(&config)?;
    Ok(Whole {
        config,
        unchecked,
        certs_skipped: false,
    })
}

/// [`read`], refusing besides what the daemon refuses of a file that loads.
pub(crate) fn starts(
    ctx: &Ctx<'_>,
    loader: &Loader,
    project: &Project,
) -> Result<Whole, Diagnostic> {
    let whole = read(ctx, loader, project)?;
    loader.certificates(&whole.config)?;
    Ok(whole)
}

/// The module types doze.hcl declares, each once, sorted (Go `moduleTypes`).
pub(crate) fn module_types(cfg: &Config) -> Vec<String> {
    let mut out: Vec<String> = cfg
        .instances
        .iter()
        .filter(|i| i.kind() == Kind::Module)
        .map(|i| i.ty.clone())
        .collect();
    out.order();
    out.dedup();
    out
}
