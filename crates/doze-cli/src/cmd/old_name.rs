//! The state folder that an older doze named another way ([`doze_projects::legacy`]): a command that starts or stops the stack
//! moves it to where this project's is looked for. Where it is this project's and cannot be moved now, nothing starts the
//! stack beside it: it would start without what doze keeps there.

use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::project::Project;
use crate::stack::{Stack, is_default, source_of};
use doze_daemon::ctl::{RunDir, StackLock, Waited};
use doze_projects::StackKey;
use doze_projects::legacy::{self, Legacy, Opts, Why};
use doze_projects::moves::Held;

/// It is this project's, and stays where it is for now.
#[derive(Debug)]
pub(crate) struct Stays {
    why: String,
    fix: &'static str,
    /// The new folder can be written, so that the stack could start without it.
    can_start: bool,
}

impl Stays {
    /// For a command that starts nothing.
    pub(crate) fn say(&self, ctx: &mut Ctx<'_>) {
        let _ = writeln!(ctx.err, "{}", self.why);
    }

    /// For one that would start the stack.
    pub(crate) fn refusal(self) -> Diagnostic {
        let d = Diagnostic::new(ids::DAEMON_REFUSED, self.why)
            .note("nothing was started: it would be without what doze keeps of it there")
            .fix(self.fix);
        match self.can_start {
            true => d.note("doze up --start-empty starts without it, and leaves it there"),
            false => d,
        }
    }
}

/// Moves it, under the stack's lock, so that a second `up` at once waits, then finds it moved and says nothing. What was
/// found is said in one line, but for what is returned. A stack that runs from there is talked to there.
pub(crate) fn adopt(ctx: &mut Ctx<'_>, project: &Project, key: &StackKey) -> Option<Stays> {
    let source = source_of(project);
    let projects = ctx.home.join("projects");
    let old = legacy::legacy_slugs(source);
    if !is_default(ctx, project, key) || !old.iter().any(|s| projects.join(s).is_dir()) {
        return None;
    }
    let was_there = key.dir().exists();
    let run = RunDir::of(key.dir());
    let mut say = |waited: &Waited| {
        let _ = writeln!(ctx.err, "{waited}…");
    };
    let held = match StackLock::take_saying(&run, None, &mut say)
        .and_then(|held| held.ok_or_else(|| std::io::ErrorKind::WouldBlock.into()))
    {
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
                can_start: false,
            });
        }
    };
    let opts = Opts {
        new_ctl_held: true,
        ..Opts::default()
    };
    let (found, held) = legacy::adopt_with(&ctx.home, source, opts, Held::given(held));
    let found = found?;
    if let Legacy::Left { why, .. } = &found
        && why.ours()
        && *why != Why::Live
        // With nothing of any block in it, or left by a person, it is no reason.
        && legacy::beside(&ctx.home, source).is_some()
    {
        let fix = match why {
            Why::Running(_) => "doze up, once that process has ended",
            Why::Move(_) if !doze_os::fs::moves_open() => {
                "doze up again: another doze may be starting it; if it says the same, check that the doze home is writable"
            }
            Why::Move(_) => "check that the doze home is writable, then doze up",
            _ => "doze up, once that is done",
        };
        if !was_there {
            unmade(key, &run, held);
        }
        return Some(Stays {
            why: found.line(),
            fix,
            can_start: true,
        });
    }
    let _ = writeln!(ctx.err, "{}", found.line());
    None
}

/// The folder that the locks were made in goes again. Both are held while their files go: who waits for one of them looks
/// whether it is still there. Then they are closed, as Windows removes no folder with an open file in it, and the folder goes
/// if nobody made anything in it since.
fn unmade(key: &StackKey, run: &RunDir, stack: Held) {
    // They may be the locks of a folder that is elsewhere now, and this one another's, with a stack in it.
    drop(stack);
    let stack = match StackLock::try_take(run) {
        Ok(Some(lock)) if !key.record().exists() => lock,
        _ => return,
    };
    let daemon = run.path().join("doze.daemon.lock");
    if let Ok(Some(held)) = doze_os::fs::try_lock(&daemon) {
        let _ = std::fs::remove_file(&daemon);
        let _ = std::fs::remove_file(run.lock_file());
        drop((held, stack));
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
            can_start: true,
        }
        .refusal()),
    }
}

// Windows renames no folder with a lock open in it.
#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn another_s_locks_stay_where_ours_went_aside() {
        let home = std::env::temp_dir().join(format!("doze-unmade-{}", std::process::id()));
        let dir = home.join("projects/shop-1");
        let key = StackKey::new(&dir);
        let run = RunDir::of(&dir);
        std::fs::create_dir_all(home.join("projects")).unwrap();
        doze_os::fs::private_dir(&dir).unwrap();
        let ours = StackLock::take(&run).unwrap();
        std::fs::rename(&dir, home.join("projects/shop-1.replaced")).unwrap();
        doze_os::fs::private_dir(&dir).unwrap();
        let theirs = StackLock::take(&run).unwrap();

        unmade(&key, &run, Held::given(ours));

        assert!(run.lock_file().exists(), "it is held by another");
        drop(theirs);
        unmade(&key, &run, Held::default());
        assert!(!dir.exists(), "nobody has it, and nothing is in it");
        std::fs::remove_dir_all(home).unwrap();
    }
}
