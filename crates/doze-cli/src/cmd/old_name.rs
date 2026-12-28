//! The state folder that an older doze named another way ([`doze_projects::legacy`]): a command that starts or stops the stack
//! moves it to where this project's is looked for. Where it is this project's and cannot be moved now, nothing starts the
//! stack beside it: it would start without what doze keeps there.

use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::project::Project;
use crate::stack::{Stack, is_default, source_of};
use doze_daemon::ctl::{RunDir, StackLock};
use doze_projects::StackKey;
use doze_projects::legacy::{self, Legacy, Opts, Why};

/// It is this project's, and stays where it is for now.
#[derive(Debug)]
pub(crate) struct Stays {
    why: String,
    fix: &'static str,
}

impl Stays {
    /// For a command that starts nothing.
    pub(crate) fn say(&self, ctx: &mut Ctx<'_>) {
        let _ = writeln!(ctx.err, "{}", self.why);
    }

    /// For one that would start the stack.
    pub(crate) fn refusal(self) -> Diagnostic {
        Diagnostic::new(ids::DAEMON_REFUSED, self.why)
            .note("nothing was started: it would be without what doze keeps of it there")
            .fix(self.fix)
    }
}

/// Moves it, under the stack's lock, so that a second `up` at once waits, then finds it moved and says nothing. What was
/// found is said in one line, but for what is returned. A stack that runs from there is talked to there.
pub(crate) fn adopt(ctx: &mut Ctx<'_>, project: &Project, key: &StackKey) -> Option<Stays> {
    let source = source_of(project);
    if !is_default(ctx, project, key) || !legacy::any(&ctx.home, source) {
        return None;
    }
    let was_there = key.dir().exists();
    let run = RunDir::of(key.dir());
    let held = match StackLock::take(&run) {
        Ok(held) => held,
        // It matters only where there is something to move.
        Err(e) => {
            let old = legacy::beside(&ctx.home, source)?;
            return Some(Stays {
                why: format!(
                    "this project's old state folder {} is not moved: the lock in {} could not be taken ({e})",
                    old.dir().display(),
                    run.path().display()
                ),
                fix: "check that the doze home is writable, then doze up",
            });
        }
    };
    let opts = Opts {
        new_ctl_held: true,
        ..Opts::default()
    };
    let found = legacy::adopt_with(&ctx.home, source, opts).0?;
    if let Legacy::Left { why, .. } = &found
        && why.ours()
        && *why != Why::Live
    {
        let fix = match why {
            Why::Running(_) => "doze up, once that process has ended",
            Why::Move(_) => "check that the doze home is writable, then doze up",
            _ => "doze up, once that is done",
        };
        if !was_there {
            unmade(key, &run);
        }
        drop(held);
        return Some(Stays {
            why: found.line(),
            fix,
        });
    }
    let _ = writeln!(ctx.err, "{}", found.line());
    None
}

/// The folder that the locks were made in goes again. Both are held meanwhile: who waits for one of them looks whether it is
/// still there.
fn unmade(key: &StackKey, run: &RunDir) {
    let daemon = run.path().join("doze.daemon.lock");
    if let Ok(Some(_held)) = doze_os::fs::try_lock(&daemon) {
        let _ = std::fs::remove_file(&daemon);
        let _ = std::fs::remove_file(run.lock_file());
        // Not with anything else in them.
        let _ = std::fs::remove_dir(run.path());
        let _ = std::fs::remove_dir(key.dir());
    }
}

/// Right before the daemon starts, whichever command starts it, the caller holding the stack's lock.
///
/// # Errors
/// The old folder is there.
pub(crate) fn refuse(ctx: &Ctx<'_>, stack: &Stack) -> Result<(), Diagnostic> {
    if !is_default(ctx, &stack.project, &stack.key) {
        return Ok(());
    }
    match legacy::beside(&ctx.home, source_of(&stack.project)) {
        None => Ok(()),
        Some(old) => Err(Stays {
            why: legacy::beside_line(&old),
            fix: "doze up, which moves it",
        }
        .refusal()),
    }
}
