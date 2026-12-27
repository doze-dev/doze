//! The arguments of `doze backup` and `doze restore`.

use super::args::DryRun;
use clap::Args;
use std::path::PathBuf;

#[derive(Debug, Args)]
pub struct Backup {
    /// Blocks to copy (none: every one that has data)
    #[arg(value_name = "name", conflicts_with = "list", add = clap_complete::ArgValueCandidates::new(crate::complete::services))]
    pub names: Vec<String>,
    /// Where to write it: a folder, or a name that ends in .tar (default: with doze's own files, where restore looks)
    #[arg(long, value_name = "path", conflicts_with = "list", value_hint = clap::ValueHint::AnyPath)]
    pub to: Option<PathBuf>,
    /// The backups there are of this project
    #[arg(long, conflicts_with = "dry_run")]
    pub list: bool,
    #[command(flatten)]
    pub dry: DryRun,
}

#[derive(Debug, Args)]
pub struct Restore {
    /// Blocks to put back (none: every one the backup has)
    #[arg(value_name = "name", add = clap_complete::ArgValueCandidates::new(crate::complete::services))]
    pub names: Vec<String>,
    /// The backup to take it from (default: the newest of this project)
    #[arg(long, value_name = "file", conflicts_with = "undo", value_hint = clap::ValueHint::FilePath)]
    pub from: Option<PathBuf>,
    /// Put back what the last restore replaced
    #[arg(long)]
    pub undo: bool,
    /// With -y: also replace data that other projects share
    #[arg(long)]
    pub shared: bool,
    /// Give a shared container the settings of doze.hcl first, for the other projects that use it too
    #[arg(long)]
    pub change_shared: bool,
    /// Put it back though the image or module here is of another version than the data
    #[arg(long)]
    pub any_version: bool,
    #[command(flatten)]
    pub dry: DryRun,
}
