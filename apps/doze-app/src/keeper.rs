//! What doze-daemon knows of the shared containers while nobody runs them, for the hub ([`doze_desk::Keeper`]): looking
//! reads the record and starts nothing; an act finds their daemon, or starts it as this program (`main.rs`).
#![allow(clippy::disallowed_methods, reason = "the hub's own threads ask")]

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use doze_control::Error;
use doze_daemon::share::{ask_daemon, events_on_disk, list_on_disk};
use doze_desk::{Asked, EVENTS_KEPT, Journal, Keeper, Recorded};

/// The real one.
#[derive(Debug, Default)]
pub(crate) struct Daemon {
    /// The journal as last read, and the file's age and length then: it is looked at every two seconds, and read when it
    /// changed.
    read: Mutex<Option<(Stamp, Arc<Journal>)>>,
}

/// When a file was last written, and how long it is.
type Stamp = (SystemTime, u64);

impl Daemon {
    fn events(&self, home: &Path) -> Arc<Journal> {
        let of = |m: std::fs::Metadata| Some((m.modified().ok()?, m.len()));
        let file = std::fs::metadata(doze_projects::shared::key(home).journal());
        let Some(stamp) = file.ok().and_then(of) else {
            return Arc::default();
        };
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, events)) = read.as_ref()
            && *at == stamp
        {
            return Arc::clone(events);
        }
        let events = Arc::new(Journal::from(events_on_disk(home, EVENTS_KEPT)));
        *read = Some((stamp, Arc::clone(&events)));
        events
    }
}

impl Keeper for Daemon {
    fn recorded(&self, home: &Path) -> Option<Result<Recorded, String>> {
        let read = list_on_disk(home)?;
        Some(read.map(|d| Recorded {
            instances: d.instances,
            crashed: d.crashed,
            events: self.events(home),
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
        let read = Daemon::default().recorded(&home).unwrap().unwrap();
        assert_eq!(read, Recorded::default());
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), 0);
        std::fs::remove_dir(&home).unwrap();
    }

    /// What the last daemon wrote is there to read, and read again only once the file is another.
    #[test]
    fn the_journal_a_daemon_left_is_read_once() {
        let home = tempfile::tempdir().unwrap();
        let file = doze_projects::shared::key(home.path()).journal();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let line = |seq: u64, kind: &str| {
            format!(
                "{{\"seq\":{seq},\"time\":\"2026-12-25T07:00:00Z\",\"kind\":\"{kind}\",\"instance\":\"pg\"}}\n"
            )
        };
        std::fs::write(&file, line(1, "wake")).unwrap();
        let daemon = Daemon::default();
        let kinds = |j: &Journal| j.iter().map(|e| e.kind.clone()).collect::<Vec<_>>();
        let first = daemon.events(home.path());
        assert_eq!(kinds(&first), ["wake"]);
        assert!(Arc::ptr_eq(&first, &daemon.events(home.path())));
        std::fs::write(&file, line(1, "wake") + &line(2, "sleep")).unwrap();
        assert_eq!(kinds(&daemon.events(home.path())), ["wake", "sleep"]);
    }
}
