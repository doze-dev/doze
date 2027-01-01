//! The stable message codes. A code never changes meaning and is never reused; a script or a search can rely on it
//! where the wording moves. Grouped by whose problem it is: 00 doze's own, 01 the command line, 02 the registry and
//! modules, 03 the project's files, 04 the machine, 05 checks, 06 updates, 07 the running
//! stack.

use crate::exit::Exit;

/// One message code and the exit class it ends a run with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Id {
    pub code: &'static str,
    pub exit: Exit,
}

const fn id(code: &'static str, exit: Exit) -> Id {
    Id { code, exit }
}

/// The command exists in the surface but needs the doze core, which the Rust port has not reached.
pub const NOT_BUILT: Id = id("DZ0001", Exit::Failed);
/// A bug in doze: says so in one line and points at `doze bug`.
pub const BUG: Id = id("DZ0002", Exit::Failed);

/// The command line is wrong (clap's own finding).
pub const USAGE: Id = id("DZ0101", Exit::Usage);
/// `--json` and `-q` together.
pub const JSON_AND_QUIET: Id = id("DZ0102", Exit::Usage);
/// `--json` on a command that has no result to give.
pub const NO_JSON: Id = id("DZ0103", Exit::Usage);

/// No registry host answered.
pub const REGISTRY_UNREACHABLE: Id = id("DZ0201", Exit::Machine);
/// The registry answered with something its key did not sign.
pub const REGISTRY_UNSIGNED: Id = id("DZ0202", Exit::Failed);
/// The registry answered with an index older than one this machine has seen.
pub const REGISTRY_OLDER: Id = id("DZ0207", Exit::Failed);
/// The registry has no module by that name.
pub const NO_SUCH_MODULE: Id = id("DZ0203", Exit::NotFound);
/// The registry answered with a file doze cannot read.
pub const REGISTRY_UNREADABLE: Id = id("DZ0204", Exit::Failed);

/// doze.hcl has a mistake: the diagnostic points at it (one error per diagnostic doze-config gives).
pub const CONFIG_INVALID: Id = id("DZ0301", Exit::ConfigInvalid);
/// No `doze.hcl` here or in any parent.
pub const NO_CONFIG: Id = id("DZ0302", Exit::NoConfig);
/// `doze.lock` cannot be read (a merge conflict, a hand edit).
pub const LOCK_UNREADABLE: Id = id("DZ0303", Exit::ConfigInvalid);
/// A config file could not be read (a permission, a folder in its place).
pub const CONFIG_UNREADABLE: Id = id("DZ0304", Exit::Failed);
/// `fmt --check`: a file's layout is not HCL's canonical one.
pub const NOT_FORMATTED: Id = id("DZ0305", Exit::Failed);
/// A config file could not be written (`fmt`): a permission, a full disk.
pub const CONFIG_UNWRITABLE: Id = id("DZ0306", Exit::Machine);

/// The doze home cannot be used.
pub const HOME_UNUSABLE: Id = id("DZ0401", Exit::Machine);
/// The browser could not be opened.
pub const NO_BROWSER: Id = id("DZ0402", Exit::Machine);
/// The person closed the administrator prompt; nothing more was changed.
pub const PROMPT_CANCELLED: Id = id("DZ0403", Exit::Failed);
/// There is no way to ask for root here (no terminal for sudo, no system prompt).
pub const NO_PROMPT: Id = id("DZ0404", Exit::Machine);
/// The privileged script ran and failed.
pub const PRIVILEGED_FAILED: Id = id("DZ0405", Exit::Machine);
/// The machine's setup could not be made (an unsupported system, a file it could not read).
pub const SETUP_FAILED: Id = id("DZ0406", Exit::Machine);
/// The `.doze` zone is switched off, so there is nothing to set up.
pub const NAMES_OFF: Id = id("DZ0407", Exit::Failed);

/// `uninstall`: some of doze is still on the computer (the notes say what, and why).
pub const NOT_ALL_REMOVED: Id = id("DZ0417", Exit::Machine);

/// `doctor` found something wrong.
pub const CHECKS_FAILED: Id = id("DZ0501", Exit::Failed);
/// `modules verify` found a pin that does not match.
pub const VERIFY_MISMATCH: Id = id("DZ0502", Exit::Failed);
/// Done, but some of it could not be checked.
pub const NOT_ALL_CHECKED: Id = id("DZ0503", Exit::Partial);

/// The newest doze is not known: the release file could not be fetched.
pub const LATEST_UNKNOWN: Id = id("DZ0601", Exit::Machine);

/// The command needs a running stack and doze is not running it.
pub const DAEMON_DOWN: Id = id("DZ0701", Exit::DaemonDown);
/// The stack declares no service (or task) by that name.
pub const NO_SUCH_SERVICE: Id = id("DZ0702", Exit::NotFound);
/// The daemon tried and it did not work: a wake, a restart, a task (its words follow).
pub const DAEMON_REFUSED: Id = id("DZ0703", Exit::Failed);
/// It took longer than `--timeout` (or the daemon's own limit).
pub const TOO_SLOW: Id = id("DZ0704", Exit::Timeout);
/// It deletes data, and there is no terminal to ask: `-y` says yes.
pub const NEEDS_YES: Id = id("DZ0705", Exit::NeedsConfirmation);
/// The daemon is there but could not be talked to: another protocol, a broken connection.
pub const DAEMON_UNREADABLE: Id = id("DZ0706", Exit::Failed);
/// Ctrl-C or SIGTERM.
pub const INTERRUPTED: Id = id("DZ0707", Exit::Interrupted);
/// Two flags that ask for different things.
pub const FLAGS_DISAGREE: Id = id("DZ0104", Exit::Usage);
/// `--run` names a run that is not kept.
pub const NO_SUCH_RUN: Id = id("DZ0708", Exit::Failed);
/// There is nothing for the command to act on (Go exits 1 here too).
pub const NOTHING_TO_DO: Id = id("DZ0709", Exit::Failed);

// DZ0307 was `doze add`'s: a block's name that was declared already.
/// `init`: what would be written does not read as a config, so nothing was written.
pub const WOULD_NOT_READ: Id = id("DZ0308", Exit::Failed);
/// `init`: there is a doze.hcl already (`--force` overwrites it).
pub const CONFIG_EXISTS: Id = id("DZ0309", Exit::Failed);
/// `init`: `-c` names a folder, and it writes one file.
pub const WAY_REFUSED: Id = id("DZ0310", Exit::Failed);
/// `modules upgrade`: a module could not be resolved again.
pub const UPGRADE_FAILED: Id = id("DZ0205", Exit::Failed);
/// `modules upgrade --check`: some pins would move.
pub const UPGRADES_WAITING: Id = id("DZ0206", Exit::Failed);
/// `bug`: the report could not be written.
pub const REPORT_UNWRITABLE: Id = id("DZ0003", Exit::Failed);
/// `open`: the app is not on this machine.
pub const NO_APP: Id = id("DZ0408", Exit::Machine);
/// `update`: this install is updated by its own tool (brew, a package manager), which the message names.
pub const SELF_UPDATE_UNSUPPORTED: Id = id("DZ0602", Exit::Failed);
/// `update`: the install tool (brew) failed or could not be run.
pub const UPDATE_FAILED: Id = id("DZ0603", Exit::Failed);
/// `output`: the stack declares no output of that name.
pub const NO_SUCH_OUTPUT: Id = id("DZ0716", Exit::NotFound);
/// `sync`: the running stack has doze.hcl as it was when it started, and `doze up` is what takes the edit.
pub const EDITED_SINCE: Id = id("DZ0717", Exit::Failed);
/// `run`: the command could not be started (not found, not runnable).
pub const COMMAND_UNRUNNABLE: Id = id("DZ0711", Exit::Failed);

/// `run`: the command ran and exited with `code`; doze exits with the same code (Go's `exitCodeError`).
pub const fn command_exit(code: u8) -> Id {
    id("DZ0710", Exit::Child(code))
}

// The containers engine (`doze containers …`). Its own codes (`DZ0409`-`DZ0416`, `DZ0712`-`DZ0715`, `DZ0717`, `DZ0106`) are
// in doze-containers-view, with the words they go with, so `dzc` answers with the same ones.

/// `doze engine …`: the noun is `doze containers`.
pub const ENGINE_WORD: Id = id("DZ0105", Exit::Usage);
/// `doze add …`: gone.
pub const ADD_GONE: Id = id("DZ0107", Exit::Usage);
