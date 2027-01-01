//! Each command's own arguments and flags. `--dry-run` is on every command that changes something; `--print` and
//! `--print-fix` stay as hidden spellings of it so that
//! older docs keep working.

use clap::Args;
use std::ffi::OsString;
use std::time::Duration;

/// Only `--dry-run`.
#[derive(Debug, Args)]
pub struct DryRun {
    /// Show what it would do; change nothing
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct Down {
    /// Do not wait: kill what has not stopped within 2 seconds, and doze itself after 15. What a database had not saved yet may be lost
    #[arg(long)]
    pub now: bool,
    /// The app says this when the computer shuts down: the stack comes back after the restart
    #[arg(long, hide = true)]
    pub for_shutdown: bool,
    #[command(flatten)]
    pub dry: DryRun,
}

#[derive(Debug, Args)]
pub struct Up {
    /// Services to bring up (default: what you pick, or everything)
    #[arg(value_name = "service", add = clap_complete::ArgValueCandidates::new(crate::complete::services))]
    pub services: Vec<String>,
    /// Stream logs after waking (Ctrl-C detaches; the stack keeps running)
    #[arg(short, long)]
    pub follow: bool,
    /// Start what was started last time, without asking
    #[arg(long, conflicts_with = "all")]
    pub last: bool,
    /// Start everything, without asking
    #[arg(long)]
    pub all: bool,
    /// Change a shared container's settings to those of doze.hcl for the other projects that use it too
    #[arg(long)]
    pub change_shared: bool,
    /// The same, for what this list says and no more: the "differs" of a refusal, as a person was shown it
    #[arg(
        long,
        value_name = "JSON",
        hide = true,
        conflicts_with = "change_shared"
    )]
    pub change_shared_as: Option<String>,
    /// Start though data stays behind in another container, or another major version starts on it, without asking
    #[arg(long)]
    pub data_agreed: bool,
    /// The same, for what this list says and no more: the "data_asks" of a refusal, as a person was shown it
    #[arg(long, value_name = "JSON", hide = true, conflicts_with = "data_agreed")]
    pub data_agreed_as: Option<String>,
    /// Start this container on what its unfinished first start left in its volume, and do not ask about it again
    #[arg(long, value_name = "service", add = clap_complete::ArgValueCandidates::new(crate::complete::services))]
    pub as_is: Vec<String>,
    /// The project's folder was moved: take over the data it had under its old name; where more than one state folder may be
    /// its own, the one that is named
    #[arg(
        long,
        value_name = "FOLDER",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "",
        conflicts_with = "start_empty"
    )]
    pub take_data: Option<String>,
    /// The project's folder was moved: start without that data, which stays where it is
    #[arg(long)]
    pub start_empty: bool,
    /// The data taken over with --take-data was not this project's: put it back where it was, and start with what was here
    /// before
    #[arg(long, conflicts_with_all = ["take_data", "start_empty"])]
    pub give_data_back: bool,
    #[command(flatten)]
    pub dry: DryRun,
}

#[derive(Debug, Args)]
pub struct Sync {
    /// Only this service
    #[arg(value_name = "service", add = clap_complete::ArgValueCandidates::new(crate::complete::services))]
    pub service: Option<String>,
    #[command(flatten)]
    pub dry: DryRun,
}

#[derive(Debug, Args)]
pub struct Status {
    /// Keep the table on screen and redraw it as things change (Ctrl-C to stop)
    #[arg(short, long)]
    pub watch: bool,
    /// Draw the dependency tree instead of the table
    #[arg(long)]
    pub graph: bool,
}

#[derive(Debug, Args)]
pub struct Env {
    /// Only these services' variables (none: every one's)
    #[arg(value_name = "service", add = clap_complete::ArgValueCandidates::new(crate::complete::services))]
    pub services: Vec<String>,
    /// KEY=value lines for a .env file
    #[arg(long)]
    pub dotenv: bool,
}

#[derive(Debug, Args)]
pub struct Output {
    /// The output to print, as its bare value (a sensitive one too); none: every one
    #[arg(value_name = "name")]
    pub name: Option<String>,
    /// Show sensitive values in the list as well
    #[arg(long)]
    pub raw: bool,
}

#[derive(Debug, Args)]
pub struct Run {
    /// Set the `doze env` variables in the command's environment
    #[arg(long)]
    pub env: bool,
    /// The command and its arguments, after --
    #[arg(last = true, required = true, value_name = "command")]
    pub command: Vec<OsString>,
}

/// Service names; none means all.
#[derive(Debug, Args)]
pub struct Names {
    /// Services to act on (none: every one)
    #[arg(value_name = "name", add = clap_complete::ArgValueCandidates::new(crate::complete::services))]
    pub names: Vec<String>,
    #[command(flatten)]
    pub dry: DryRun,
}

/// At least one service name.
#[derive(Debug, Args)]
pub struct SomeNames {
    /// Services to act on
    #[arg(value_name = "name", required = true, add = clap_complete::ArgValueCandidates::new(crate::complete::services))]
    pub names: Vec<String>,
    #[command(flatten)]
    pub dry: DryRun,
}

#[derive(Debug, Args)]
pub struct Task {
    /// The task to run (none: list them)
    #[arg(value_name = "name", add = clap_complete::ArgValueCandidates::new(crate::complete::tasks))]
    pub name: Option<String>,
    #[command(flatten)]
    pub dry: DryRun,
}

#[derive(Debug, Args)]
pub struct Pin {
    /// Services to keep awake
    #[arg(value_name = "name", required = true, add = clap_complete::ArgValueCandidates::new(crate::complete::services))]
    pub names: Vec<String>,
    /// Unpin: let them sleep again when idle
    #[arg(long, conflicts_with = "toggle")]
    pub off: bool,
    /// Flip each one, as the app's pin switch does
    #[arg(long)]
    pub toggle: bool,
    #[command(flatten)]
    pub dry: DryRun,
}

#[derive(Debug, Args)]
pub struct Logs {
    /// Services whose output to show (none: every one, merged by time)
    #[arg(value_name = "name", add = clap_complete::ArgValueCandidates::new(crate::complete::services))]
    pub names: Vec<String>,
    /// Keep printing as lines are written (Ctrl-C to stop)
    #[arg(short, long)]
    pub follow: bool,
    /// Which run: 0 the newest, -1 the one before, N a run by number
    #[arg(
        long,
        value_name = "n",
        allow_negative_numbers = true,
        default_value_t = 0
    )]
    pub run: i64,
    /// How many lines from the end of the run (default 200)
    #[arg(short = 'n', long, value_name = "n")]
    pub tail: Option<u32>,
    /// Only lines newer than this long ago, e.g. 10m
    #[arg(long, value_name = "duration", value_parser = super::values::duration)]
    pub since: Option<Duration>,
}

/// One service, by name.
#[derive(Debug, Args)]
pub struct Service {
    /// The service
    #[arg(value_name = "name", add = clap_complete::ArgValueCandidates::new(crate::complete::services))]
    pub name: String,
}
