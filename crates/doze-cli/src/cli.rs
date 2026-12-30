//! The command surface: every command, alias and flag, with
//! help that says what each does in plain words. Groups for `--help` are in [`crate::help`].

pub mod args;
pub mod data;
mod examples;
pub mod setup;
pub mod values;

use args::*;
use clap::{Args, Parser, Subcommand};
use setup::*;
use std::path::PathBuf;
use std::time::Duration;

/// `doze`.
#[derive(Debug, Parser)]
#[command(
    name = "doze",
    disable_version_flag = true,
    about = "Real local services and containers, side by side: each wakes on its first connection and sleeps when idle",
    args_conflicts_with_subcommands = false
)]
pub struct Cli {
    #[command(flatten)]
    pub global: Global,
    /// Print the doze version, as `doze version` does
    #[arg(short = 'V', long)]
    pub version: bool,
    #[command(subcommand)]
    pub command: Option<Cmd>,
}

/// The flags every command takes.
#[derive(Debug, Args)]
#[command(next_help_heading = "Flags for every command")]
pub struct Global {
    /// Path to doze.hcl (a directory: all its *.hcl together); found here or in a parent when not given
    #[arg(short = 'c', long, global = true, value_name = "path")]
    pub config: Option<PathBuf>,
    /// Set a config variable (repeatable)
    #[arg(long = "var", global = true, value_name = "name=value", value_parser = values::var)]
    pub vars: Vec<(String, String)>,
    /// Print the result as one JSON envelope, doze/v1 (DOZE_JSON=1)
    #[arg(long, global = true)]
    pub json: bool,
    /// Print nothing on stdout: the exit code is the answer (of containers, images and volumes: their ids)
    #[arg(short, long, global = true)]
    pub quiet: bool,
    /// Answer yes to the question a command asks (DOZE_YES=1); one about another project's containers or an unfinished first start is still asked
    #[arg(short = 'y', long, global = true)]
    pub yes: bool,
    /// How long to wait for one service to become ready, not counting the time its image takes to download
    #[arg(long, global = true, value_name = "duration", value_parser = values::duration, default_value = "5m")]
    pub timeout: Duration,
    /// No colour (NO_COLOR=1)
    #[arg(long, global = true)]
    pub no_color: bool,
}

/// Every command. The order here is the order within each help group.
#[derive(Debug, Subcommand)]
pub enum Cmd {
    // The stack
    /// Bring the stack up in the background: converge it with doze.hcl, then wake every service
    Up(Up),
    /// Stop everything in this project and doze with it, then check nothing is left running; it stays down until doze up
    Down(Down),
    /// Make what module blocks declare and the running stack lacks (topics, buckets, queues); after an edit, doze up does it
    Sync(Sync),
    /// Every service: its state, its address and what it uses
    #[command(after_help = examples::STATUS)]
    #[command(visible_aliases = ["tree", "ls", "ps"])]
    Status(Status),
    /// The services' connection variables, as exports to eval (or lines for a .env)
    ///
    /// The addresses are the running daemon's: when doze is stopped this starts it, and wakes no service.
    Env(Env),
    /// The stack's output values (a sensitive one shows when asked for by name)
    ///
    /// The values are the running daemon's: when doze is stopped this starts it, and wakes no service.
    Output(Output),
    /// Run a command with the stack up (with --env, its variables set)
    Run(Run),

    // Containers
    /// Containers and the engine that runs them: the list, its state, the Docker socket (alias cs)
    #[command(visible_alias = "cs", override_help = crate::cmd::containers::help())]
    Containers(doze_containers_cli::args::Containers),

    // One service
    /// Wake services now, with what they depend on (no name: everything)
    #[command(after_help = examples::WAKE)]
    #[command(visible_alias = "boot")]
    Wake(Names),
    /// Put services to sleep, keeping their data (no name: everything awake)
    #[command(after_help = examples::SLEEP)]
    #[command(visible_alias = "reap")]
    Sleep(Names),
    /// Stop services and start them again
    #[command(after_help = examples::RESTART)]
    Restart(SomeNames),
    /// Delete services' data; each starts fresh on its next wake
    Reset(SomeNames),
    /// Copy the services' data into one file (no name: everything's); they sleep while it is copied
    #[command(after_help = examples::BACKUP)]
    Backup(data::Backup),
    /// Put a backup's data back, keeping what is there now for the way back
    #[command(after_help = examples::RESTORE)]
    Restore(data::Restore),
    /// Run a task now, or list the tasks and how they last ran
    #[command(after_help = examples::TASK)]
    Task(Task),
    /// Keep services awake past their idle time (--off lets them sleep again)
    #[command(after_help = examples::PIN)]
    #[command(visible_alias = "keepawake")]
    Pin(Pin),
    /// Take services out of this run: stop them, and nothing wakes them until doze on
    Off(SomeNames),
    /// Put services back into this run; each wakes on its next connection
    On(SomeNames),
    /// What services printed, also while asleep, after a crash, or with doze down
    #[command(after_help = examples::LOGS)]
    Logs(Logs),
    /// A service's connect line (pipe it to your clipboard)
    ///
    /// The address is the running daemon's: when doze is stopped this starts it, and wakes no service.
    /// A port that a container has beside its main one goes by both names: `doze url rabbitmq.web`.
    #[command(visible_alias = "copy")]
    Url(Service),
    /// Open a service's own client, signed in: the one on this machine, or the one inside its container
    ///
    /// The client is picked by the service's URL: psql for postgres://, valkey-cli or redis-cli for redis://, and so on.
    /// Wakes the service, and starts doze first when it is stopped.
    Connect(Service),
    /// Why a service is awake or asleep: what woke it, what keeps it, when it sleeps
    #[command(after_help = examples::WHY)]
    Why(Service),

    // Set up and edit
    /// Write a doze.hcl for this project from what it finds, saying why (or a wizard)
    #[command(after_help = examples::INIT)]
    Init(Init),
    /// Check doze.hcl (offline: runs nothing, writes nothing)
    #[command(after_help = examples::LINT)]
    Lint(Lint),
    /// Format doze.hcl and its sibling *.doze.hcl files
    #[command(after_help = examples::FMT)]
    Fmt(Fmt),
    /// Check this machine and project for what would stop doze, and say how to fix it
    #[command(after_help = examples::DOCTOR)]
    Doctor(Doctor),
    /// One-time machine setup for .doze names (the same as doze doctor --fix)
    #[command(after_help = examples::DNS_SETUP)]
    DnsSetup(DnsSetup),
    /// Set this machine up for the stack's own domains: routes and https (one sudo)
    #[command(after_help = examples::TRUST)]
    Trust(Trust),
    /// What you set for doze on this computer, for every project: whether they come back after a restart
    #[command(after_help = examples::SETTINGS)]
    Settings(Settings),

    // The app
    /// Open the doze app at this project, or a module's web console (--console)
    #[command(after_help = examples::OPEN)]
    Open(Open),

    // Modules and the lockfile
    /// The modules the stack uses: each pin in doze.lock and the newest release that fits
    #[command(visible_alias = "mod", after_help = examples::MODULES)]
    Modules(Modules),

    // Other
    /// Print the doze version
    Version,
    /// Update doze the way it was installed; what is awake restarts once on the new one
    #[command(after_help = examples::UPDATE)]
    Update(DryRun),
    /// Take doze off this computer: it shows what goes and asks first; your data stays
    #[command(after_help = examples::UNINSTALL)]
    Uninstall(Uninstall),
    /// Write a bug report (versions, the stack's shape, recent logs) to a file
    #[command(after_help = examples::BUG)]
    Bug,
    /// Print the completion script for a shell
    #[command(after_help = examples::COMPLETION)]
    Completion(Completion),

    /// `doze engine …` is an early name for `doze containers …`: answered with the right one.
    #[command(name = "engine", hide = true)]
    Engine(EngineWord),

    /// Gone: write the block in doze.hcl yourself
    #[command(name = "add", hide = true)]
    Add(AddWord),

    /// The background refresh: the release file and module documentation, within the network budget.
    #[command(name = "__refresh", hide = true)]
    Refresh(Refresh),
}

/// `doze engine …`: never shipped; the noun is `doze containers`.
#[derive(Debug, clap::Args)]
pub struct EngineWord {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub rest: Vec<String>,
}
