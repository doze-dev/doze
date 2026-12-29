//! The machine the privileged commands (`dns-setup`, `trust`, `doctor --fix`) set up: what is checked
//! ([`doze_doctor::Machine`]), how its one script is run as root, and the network daemon the setup installs, which is
//! this same program started with [`doze_names::HELPER_ARG`].
//!
//! The script is run by the [`crate::Host`]: the real process asks sudo on the terminal, or the system's administrator
//! prompt when the app asked for it ([`PROMPT_ENV`]); a test's host records it and runs nothing.

use crate::ctx::{CANCELLED, Ctx, PROMPT_ENV, Refused};
use crate::diag::{Diagnostic, ids};
use doze_doctor::Machine;
use doze_names::setup::{By, Daemon, How, Options, Os, Plan, Setup, Shell, run_parts, setup_user};
use std::io;
use std::path::Path;

/// The machine as this run sees it: its system files (the host's), the doze home, this program as the daemon.
pub(crate) fn machine(ctx: &Ctx<'_>) -> Machine {
    let program = ctx
        .host
        .exe()
        .unwrap_or_else(|| std::path::PathBuf::from("doze"));
    Machine {
        setup: Setup {
            os: Os::native(),
            paths: ctx.host.setup_paths(),
            home: ctx.home.clone(),
            daemon: Daemon {
                program,
                args: vec![doze_names::HELPER_ARG.to_owned()],
            },
            user: setup_user().ok(),
            by: By::Doze,
            leaves_older: false,
        },
        zone_off: doze_doctor::zone_off(ctx.var(doze_names::ENV_ZONE).as_deref()),
        homes: doze_doctor::other_homes(ctx.host.person_home(), &ctx.home),
    }
}

/// Whether the person asked for the system's prompt instead of sudo (the app does, it has no terminal).
pub(crate) fn prompt(ctx: &Ctx<'_>) -> bool {
    ctx.var(PROMPT_ENV).as_deref() == Some("1")
}

/// What a refused or failed privileged run says: a cancelled prompt in the words the app looks for (exit 1), no way
/// to ask (exit 10), a failed script with what it was for (exit 10).
pub(crate) fn refused(r: &Refused, plan: &Plan) -> Diagnostic {
    match r {
        Refused::Cancelled => Diagnostic::new(ids::PROMPT_CANCELLED, CANCELLED)
            .note("nothing more was changed; run the command again to finish"),
        Refused::Unsupported => {
            Diagnostic::new(ids::NO_PROMPT, r.to_string()).fix("run it in a terminal")
        }
        // macOS's own trust dialog was closed: said in its own words, last, so the app shows them as they are.
        Refused::Dialog { why, .. } => Diagnostic::new(ids::PROMPT_CANCELLED, why.clone()),
        Refused::NotTrusted(why) => Diagnostic::new(ids::PRIVILEGED_FAILED, why.clone())
            .note("the rest of it was done: https:// works once the certificate is trusted"),
        Refused::NotBegun(why) => Diagnostic::new(
            ids::PRIVILEGED_FAILED,
            format!("nothing was done as an administrator: {why}"),
        )
        .note("nothing more was changed; run the command again to finish"),
        Refused::Failed(why) => Diagnostic::new(
            ids::PRIVILEGED_FAILED,
            format!("the privileged step failed ({}): {why}", plan.what),
        ),
    }
}

/// What a setup step that is not the script says (reading the machine, the authority's files).
pub(crate) fn failed(e: &doze_names::Error) -> Diagnostic {
    Diagnostic::new(ids::SETUP_FAILED, e.to_string())
}

/// `--check` found something missing: exit 1 with the command that sets it up.
pub(crate) fn missing(what: &str, fix: &str) -> Diagnostic {
    Diagnostic::new(ids::CHECKS_FAILED, format!("{what} not set up"))
        .fix(format!("{fix} (one sudo)"))
}

/// Runs `plan` as root on the real machine (the real process's [`crate::Host::privileged`]): its own shell when it is
/// root already, the system's prompt when asked for and there is one (Go `adminprompt.Requested`), else sudo on the
/// terminal. What the script prints goes to stderr, so `--json`'s stdout is the envelope alone.
///
/// The plan's person parts (macOS's trust settings) run as the person around it, so macOS can show its own dialog for
/// them: in root's script they are refused wherever there is no window for that dialog (the app's prompt). A removal
/// of trust runs first, so a cancel there leaves everything as it was; a trust runs last, after root added the
/// certificate.
pub(crate) fn run_as_root(plan: &Plan, prompt: bool) -> Result<(), Refused> {
    use doze_names::setup::run_as_user;
    doze_os::guard::real_machine(
        "a privileged script (sudo, the administrator prompt or macOS's dialog)",
    );
    run_parts(
        plan,
        |part, script| {
            doze_containers_cli::to_stderr(&format!("{}\n", part.asking()));
            run_as_user(script, part)
        },
        |plan| root_part(plan, prompt, Path::new("sudo")),
    )
}

/// Root's part of `plan`, by the program `sudo` where it is asked for on the terminal. A no is never told from what the script
/// exits with: whoever goes on after a script that failed must not go on after a password that was refused.
///
/// # Errors
/// Why it did not run, or how it failed.
pub fn root_part(plan: &Plan, prompt: bool, sudo: &Path) -> Result<(), Refused> {
    use doze_os::privilege::{AdminError, admin, admin_supported, begun, is_privileged};
    let root = is_privileged().unwrap_or(false);
    if plan.shell == Shell::Sh {
        if !root && prompt && admin_supported() {
            return admin(&plan.what, &plan.script).map_err(|e| match e {
                AdminError::Cancelled => Refused::Cancelled,
                AdminError::Unsupported => Refused::Unsupported,
                AdminError::NotBegun(why) => Refused::NotBegun(why),
                AdminError::Failed(why) => Refused::Failed(why),
            });
        }
        let to_root = if root {
            Path::new("/usr/bin/env")
        } else {
            doze_containers_cli::to_stderr(&format!("doze needs sudo once: {}\n", plan.what));
            sudo
        };
        return match begun::run(std::process::Command::new(to_root), &plan.script) {
            Ok((s, _)) if s.success() => Ok(()),
            Ok((s, true)) => Err(Refused::Failed(format!("the script exited with {s}"))),
            Ok((s, false)) => Err(Refused::NotBegun(format!("sudo did not run it ({s})"))),
            Err(e) => Err(Refused::NotBegun(format!("{}: {e}", to_root.display()))),
        };
    }
    // PowerShell (Windows): UAC through doze-names, or the process's own shell when elevated already.
    let mut err = io::stderr();
    let mut o = Options {
        out: &mut err,
        how: How::Prompt,
    };
    doze_names::setup::run_plan(&mut o, plan).map_err(|e| {
        let (why, began) = match e {
            doze_names::Error::Privileged { why, .. } => (
                why.to_string(),
                why.kind() != io::ErrorKind::PermissionDenied,
            ),
            other => (other.to_string(), true),
        };
        // ERROR_CANCELLED (1223): the person said no to UAC.
        if why.contains("1223") || why.to_ascii_lowercase().contains("cancel") {
            Refused::Cancelled
        } else if began {
            Refused::Failed(why)
        } else {
            Refused::NotBegun(why)
        }
    })
}
