//! The Files tab's asks of the engine, each on a short-lived connection of its own: call them off the UI thread. A
//! fixed state answers from the boards' tree.

use std::path::Path;

use doze_containers_client::control::{DirListing, FileChunk, VmPhase};
use doze_containers_client::files::ASLEEP;
use doze_containers_client::{ErrorCode, Fault};

use super::EngineSource;
use crate::containers::files::{Listed, PREVIEW_MOST, Preview, fixture, listed, previewed, save};
use crate::hub::Hub;

fn no_engine() -> Fault {
    Fault::new(ErrorCode::Internal, "no containers engine is connected")
}

/// A connection to the engine, where there is one: the engine runs only on unix.
#[cfg(unix)]
type Conn = doze_containers_client::Client;
#[cfg(not(unix))]
enum Conn {}

#[cfg(not(unix))]
impl Conn {
    fn files(&mut self, _: &str, _: &str, _: bool) -> Result<DirListing, Fault> {
        match *self {}
    }

    fn read(&mut self, _: &str, _: &str, _: (u64, u32), _: bool) -> Result<FileChunk, Fault> {
        match *self {}
    }
}

impl Hub {
    fn files_ask<T>(
        &self,
        (fixed, wake): (impl FnOnce() -> Result<T, Fault>, bool),
        ask: impl FnOnce(&mut Conn) -> Result<T, Fault>,
    ) -> Result<T, Fault> {
        match &self.shared.o.engine {
            // A fixed engine whose VM sleeps refuses as the engine does, unless a person asked to wake it.
            EngineSource::Fixed(e)
                if !wake && e.engine.as_ref().is_some_and(|v| v.vm == VmPhase::Asleep) =>
            {
                Err(Fault::new(
                    ErrorCode::Conflict,
                    format!("{ASLEEP}: wake it to browse its files"),
                ))
            }
            EngineSource::Fixed(_) => fixed(),
            EngineSource::Off => Err(no_engine()),
            #[cfg(unix)]
            EngineSource::Socket(s) => {
                if !doze_containers_client::daemon_runs(s) {
                    return Err(Fault::new(
                        ErrorCode::Internal,
                        "the containers engine is not running",
                    ));
                }
                let mut c =
                    doze_containers_client::Client::connect_as(s, "app", env!("CARGO_PKG_VERSION"))
                        .map_err(|e| Fault::new(ErrorCode::Internal, e.to_string()))?;
                ask(&mut c)
            }
            #[cfg(not(unix))]
            EngineSource::Socket(_) => {
                let _ = ask;
                Err(Fault::new(
                    ErrorCode::Unsupported,
                    "the containers engine does not run on this system",
                ))
            }
        }
    }

    fn files_list(&self, name: &str, path: &str, wake: bool) -> Result<DirListing, Fault> {
        self.files_ask((|| fixture::listing(path), wake), |c| {
            c.files(name, path, wake)
        })
    }

    fn files_read(
        &self,
        name: &str,
        path: &str,
        at: (u64, u32),
        wake: bool,
    ) -> Result<FileChunk, Fault> {
        self.files_ask((|| fixture::read(path, at.0, at.1), wake), |c| {
            c.read(name, path, at, wake)
        })
    }

    /// The folder `path` of the container `name`: never wakes the VM unless `wake` (a person pressed Wake).
    #[must_use]
    pub fn container_files(&self, name: &str, path: &str, wake: bool) -> Listed {
        listed(self.files_list(name, path, wake))
    }

    /// The preview of the file `path` of the container `name`: its first [`PREVIEW_MOST`] bytes; a larger
    /// file says so instead.
    #[must_use]
    pub fn container_preview(&self, name: &str, path: &str, wake: bool) -> Preview {
        previewed(self.files_read(name, path, (0, PREVIEW_MOST), wake))
    }

    /// Saves the file `path` of the container `name` into the folder `into` (the person's Downloads), under its own
    /// name, a number added when that is taken. A person asked for it, so it may wake the VM.
    ///
    /// # Errors
    /// The engine's refusal, the file changing while it is read, or the folder refusing the copy.
    pub fn container_save(
        &self,
        name: &str,
        path: &str,
        into: &Path,
    ) -> Result<(String, u64), String> {
        let read = doze_containers_client::files::READ_MOST;
        save(into, crate::containers::files::base(path), |at| {
            self.files_read(name, path, (at, read), true)
        })
    }
}
