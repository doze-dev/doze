//! What doze-daemon knows of the shared containers while nobody runs them, for the hub ([`doze_desk::Keeper`]): looking
//! reads the record and starts nothing; an act finds their daemon, or starts it as this program (`main.rs`).

use std::path::Path;

use doze_control::Error;
use doze_daemon::share::{ask_daemon, list_on_disk};
use doze_desk::{Asked, Keeper, Recorded};

/// The real one.
#[derive(Debug)]
pub(crate) struct Daemon;

impl Keeper for Daemon {
    fn recorded(&self, home: &Path) -> Option<Result<Recorded, String>> {
        let read = list_on_disk(home)?;
        Some(read.map(|d| Recorded {
            instances: d.instances,
            crashed: d.crashed,
        }))
    }

    fn ask(&self, home: &Path, twice: bool, ask: Asked<'_>) -> Result<(), Error> {
        let exe = std::env::current_exe().map_err(Error::Io)?;
        let version = doze_cli::ctx::build().version;
        ask_daemon(home, exe, &version, twice, ask)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// A look at a home where nothing was ever shared finds nothing, and leaves nothing: no daemon, no folder.
    #[test]
    fn a_look_starts_and_writes_nothing() {
        let home = std::env::temp_dir().join(format!("doze-app-keeper-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let read = Daemon.recorded(&home).unwrap().unwrap();
        assert_eq!(read, Recorded::default());
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), 0);
        std::fs::remove_dir(&home).unwrap();
    }
}
