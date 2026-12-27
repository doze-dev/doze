//! `volume`: the engine's volumes.

use clap::{Args, Subcommand};

/// `volume [ls|create|rm|cp]`; with none, the list.
#[derive(Debug, Args)]
pub struct Volumes {
    #[command(subcommand)]
    pub command: Option<VolumeCmd>,
}

#[derive(Debug, Subcommand)]
pub enum VolumeCmd {
    /// Every volume: its size and what uses it (the same as `volume` alone)
    #[command(visible_alias = "list")]
    Ls,
    /// Make an empty volume, for a container to mount with -v
    Create {
        /// Its name
        #[arg(value_name = "volume")]
        name: String,
    },
    /// Remove volumes and what is in them (asks first; one that a container uses stays)
    #[command(visible_alias = "remove")]
    Rm {
        /// The volumes
        #[arg(required = true, value_name = "volume")]
        names: Vec<String>,
    },
    /// Copy all that is in a volume out, into a new folder of this machine
    Cp {
        /// The volume
        #[arg(value_name = "volume")]
        name: String,
        /// The folder: one that is not there yet, or is empty
        folder: std::path::PathBuf,
        /// Copy also while a container that uses it is awake, though what it is writing may be half there
        #[arg(long)]
        force: bool,
    },
}
