//! The arguments of the commands that set a project up, open the app, look after modules, and the rest.

use super::args::DryRun;
use super::values::Shell;
use clap::{Args, Subcommand};

#[derive(Debug, Args)]
pub struct Init {
    /// Ask instead of reading the project
    #[arg(long)]
    pub wizard: bool,
    /// Overwrite an existing doze.hcl
    #[arg(long)]
    pub force: bool,
    #[command(flatten)]
    pub dry: DryRun,
}

#[derive(Debug, Args)]
pub struct Settings {
    /// The setting; without one, all of them
    #[arg(add = clap_complete::ArgValueCandidates::new(|| crate::cmd::settings::NAMES.map(clap_complete::CompletionCandidate::new).into()))]
    pub name: Option<String>,
    /// What it becomes: on or off
    #[arg(requires = "name")]
    pub value: Option<String>,
}

/// `doze add …`: gone. What it took is still read, so that whoever types it is told that and not of a flag.
#[derive(Debug, Args)]
pub struct AddWord {
    pub what: Option<String>,
    #[arg(hide = true)]
    pub name: Option<String>,
    #[arg(long, hide = true)]
    pub version: Option<String>,
    #[arg(long, hide = true)]
    pub port: Option<String>,
    #[arg(long = "as", hide = true)]
    pub run_as: Option<String>,
    #[arg(long, hide = true)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct Lint {
    /// Also run the modules, which may download and pin them in doze.lock
    #[arg(long)]
    pub modules: bool,
    /// Also refuse what doze up refuses before it starts anything (doze update asks this of the new doze)
    #[arg(long, hide = true, conflicts_with = "modules")]
    pub to_start: bool,
    /// With --to-start: as after `doze up --change-shared`; changes nothing itself
    #[arg(long, hide = true, requires = "to_start")]
    pub change_shared: bool,
    /// The same, for what this list says and no more
    #[arg(
        long,
        value_name = "JSON",
        hide = true,
        requires = "to_start",
        conflicts_with = "change_shared"
    )]
    pub change_shared_as: Option<String>,
    /// With --to-start: as after a yes to this, the "data_asks" of a refusal, and no more
    #[arg(long, value_name = "JSON", hide = true, requires = "to_start")]
    pub data_agreed_as: Option<String>,
}

#[derive(Debug, Args)]
pub struct Fmt {
    /// Write nothing; list the files that would change and exit 1 if any would
    #[arg(long)]
    pub check: bool,
    #[command(flatten)]
    pub dry: DryRun,
}

#[derive(Debug, Args)]
pub struct Doctor {
    /// Run the one-time machine setup for .doze names (one sudo)
    #[arg(long)]
    pub fix: bool,
    /// Only look: make none of the repairs doctor makes on its own (no password, through doze's repair helper)
    #[arg(long, conflicts_with_all = ["fix", "print_fix"])]
    pub look: bool,
    /// Show the setup script instead of running it (with --fix)
    #[arg(long)]
    pub dry_run: bool,
    /// The published spelling of --fix --dry-run
    #[arg(long, hide = true)]
    pub print_fix: bool,
    /// Also show the last lines of the certificate authority's history (what made, rotated or removed it)
    #[arg(short, long)]
    pub verbose: bool,
}

#[derive(Debug, Args)]
pub struct DnsSetup {
    /// Report what is set up (no sudo)
    #[arg(long)]
    pub check: bool,
    /// Remove the setup (needs sudo)
    #[arg(long)]
    pub uninstall: bool,
    /// Show the privileged script instead of running it
    #[arg(long, alias = "print")]
    pub dry_run: bool,
    /// Also set up this stack's domains in the same run (the app names each stack; repeatable)
    #[arg(long, value_name = "dir", hide = true)]
    pub stack: Vec<std::path::PathBuf>,
    /// Also set up the domains of every stack doctor reports on (the app's Fix everything)
    #[arg(long, hide = true, conflicts_with = "stack")]
    pub all_stacks: bool,
    /// Also put this doze on the PATH (/usr/local/bin/doze) in the same run (the app names its own)
    #[arg(long, value_name = "program", hide = true)]
    pub link_path: Option<std::path::PathBuf>,
}

#[derive(Debug, Args)]
pub struct Trust {
    /// Report what is set up (no sudo)
    #[arg(long)]
    pub check: bool,
    /// Remove this stack's routes (needs sudo); the certificate authority stays: doze dns-setup --uninstall removes it
    #[arg(long)]
    pub remove: bool,
    /// Make a new certificate authority and trust it
    #[arg(long)]
    pub rotate: bool,
    /// Remove an earlier doze certificate whose key is gone (its SHA-256, or the first 8+ characters), with the rest of
    /// the machine's repair, under one password
    #[arg(long, value_name = "sha256", conflicts_with_all = ["check", "remove", "rotate"])]
    pub forget: Option<String>,
    /// Show the privileged script instead of running it
    #[arg(long, alias = "print")]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct Open {
    /// A project directory, or a doze:// link to a stack or service
    #[arg(value_name = "dir|link")]
    pub target: Option<String>,
    /// Open the window at this service
    #[arg(long, value_name = "service")]
    pub show: Option<String>,
    /// Open this service's web console (the aws console, kafka's, a container's page) in the browser; with --json only
    /// print its address
    #[arg(long, value_name = "name", conflicts_with = "show")]
    pub console: Option<String>,
}

#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct Modules {
    #[command(subcommand)]
    pub command: Option<ModulesCmd>,
}

#[derive(Debug, Subcommand)]
pub enum ModulesCmd {
    /// Move module pins in doze.lock to the newest releases that fit
    #[command(after_help = super::examples::UPGRADE)]
    Upgrade(Upgrade),
    /// A module's documentation: what it runs, an example, every argument
    Docs(Docs),
    /// Re-check every pin in doze.lock against the signed registry index
    Verify,
}

#[derive(Debug, Args)]
pub struct Upgrade {
    /// Modules to move (default: all)
    #[arg(value_name = "module")]
    pub modules: Vec<String>,
    /// Report what would move without changing doze.lock (exit 1 if any would)
    #[arg(long)]
    pub check: bool,
    #[command(flatten)]
    pub dry: DryRun,
}

#[derive(Debug, Args)]
pub struct Docs {
    /// aws, kafka, … (or namespace/module)
    #[arg(value_name = "module")]
    pub module: String,
    /// Open its page on the registry site instead; with --json only print its address
    #[arg(long)]
    pub web: bool,
}

#[derive(Debug, Args)]
pub struct Uninstall {
    /// Delete your data too: databases, images, volumes (asks for a typed word; with --yes it does not)
    #[arg(long)]
    pub delete_data: bool,
    /// Show what goes and what stays, changing nothing
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct Completion {
    #[arg(value_name = "shell")]
    pub shell: Shell,
}

#[derive(Debug, Args)]
pub struct Refresh {
    /// Fetch the release file
    #[arg(long)]
    pub latest: bool,
    /// Fetch this module's index and documentation
    #[arg(long = "module", value_name = "source")]
    pub modules: Vec<String>,
}
