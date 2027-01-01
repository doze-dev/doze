//! A shell in a container for the app's Shell tab: `container.exec` with a terminal (`bash`, else `sh`), its stream
//! carried on two threads of its own (one reads the shell, one writes to it), and how it ended from the engine's
//! events (`ExecExited`, heard by the hub's events thread). Nothing here polls: each thread blocks on its socket
//! or its channel, and the session ends when the shell does or the app drops its link.

use super::EngineSource;
use crate::containers::shell::{ShellLink, ShellOut, fixture};
use crate::hub::Hub;

#[cfg(unix)]
#[path = "shell_socket.rs"]
mod socket;

impl Hub {
    /// Opens a shell in the container `who` (its id or its name) with a terminal of `size` (columns, rows). A sleeping container is
    /// woken by it: call it only when a person asked. The link's `from` says `Began`, then what the shell writes,
    /// then `Ended` or `Failed`; dropping its `to` ends the session.
    #[must_use]
    pub fn container_shell(&self, who: &str, size: (u16, u16)) -> ShellLink {
        let (to, keys) = async_channel::unbounded();
        let (out, from) = async_channel::unbounded();
        let mut pump = None;
        match &self.shared.o.engine {
            EngineSource::Fixed(_) => pump = Some(fixture::run(&self.called(who), keys, out)),
            EngineSource::Off => {
                let _ = out.try_send(ShellOut::Failed(
                    "no containers engine is connected".to_owned(),
                ));
            }
            #[cfg(unix)]
            EngineSource::Socket(s) => {
                socket::start(&self.shared, s.clone(), (who.to_owned(), size), keys, out);
            }
            #[cfg(not(unix))]
            EngineSource::Socket(_) => {
                let _ = (keys, size);
                let _ = out.try_send(ShellOut::Failed(
                    "the containers engine does not run on this system".to_owned(),
                ));
            }
        }
        ShellLink { to, from, pump }
    }
}
