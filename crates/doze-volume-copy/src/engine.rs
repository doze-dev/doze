//! The containers engine that has the volumes.

use doze_containers_client::place::Place;
use std::path::{Path, PathBuf};

/// Its two sockets: the control protocol's, and Docker's, whose tar streams carry the data.
#[derive(Debug, Clone)]
pub struct Engine {
    pub socket: PathBuf,
    pub docker: PathBuf,
    /// What the engine is told is asking.
    pub who: &'static str,
}

impl Engine {
    /// The one of the doze home `home`.
    #[must_use]
    pub fn of(home: &Path) -> Engine {
        let place = Place::here(home, doze_os::guard::kept_from_the_machine());
        Engine {
            socket: place.socket(),
            docker: place.docker_socket(),
            who: "doze backup",
        }
    }
}
