//! `--shared`: the machine's shared stack (`doze_projects::shared`) from any folder. It is `-c` with that stack's
//! folder, so a command needs no code of its own for it; here is what differs: the two flags together, and the words
//! when there is no shared stack yet.

use crate::cli::Global;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::Mode;
use std::path::{Path, PathBuf};

/// There is no shared stack on this machine: for the commands that go on without a project.
pub(crate) const NONE: &str = "this machine has no shared stack yet";

/// Refuses a stack that would not start for one of its `use` blocks. Asked before a running daemon is stopped to read
/// doze.hcl again: the new one would refuse the file, and the stack would be down.
///
/// The one place a command asks this, so that the shared stack is asked for its containers here once doze can: what it
/// refuses is refused before anything is stopped, too.
pub(crate) fn can_start(cfg: &doze_config::Config) -> Result<(), Diagnostic> {
    match doze_daemon::shares::refused(cfg) {
        Some(why) => Err(Diagnostic::new(ids::NOT_BUILT, why).fix(doze_daemon::shares::FIX)),
        None => Ok(()),
    }
}

/// The path the command line names a config with: `-c`'s, or the shared stack's folder under the doze home `home`.
/// Both flags at once are refused, whether or not they agree.
pub(crate) fn config_of(g: &Global, home: &Path) -> Result<Option<PathBuf>, Diagnostic> {
    match (g.shared, &g.config) {
        (true, Some(_)) => Err(Diagnostic::new(
            ids::FLAGS_DISAGREE,
            "--shared and -c both say which stack",
        )
        .fix("use one")),
        (true, None) => Ok(Some(doze_projects::shared::dir(home))),
        (false, config) => Ok(config.clone()),
    }
}

/// An error (exit 6) when `--shared` was given and there is no such stack: what is missing, and what makes it.
pub(crate) fn require(ctx: &Ctx<'_>, mode: &Mode) -> Result<(), Diagnostic> {
    if !mode.shared || crate::project::find(&ctx.cwd, mode.config.as_deref()).is_some() {
        return Ok(());
    }
    let file = doze_projects::shared::dir(&ctx.home).join(crate::project::CONFIG);
    let file = file.display();
    Err(
        Diagnostic::new(ids::NO_CONFIG, format!("{NONE}: there is no {file}")).fix(format!(
            "write {file} by hand, then doze up --{}",
            doze_projects::shared::NAME
        )),
    )
}
