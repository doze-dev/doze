//! The daemon of the shared containers may be older than the login that has the containers engine: on Linux the engine's
//! socket is a group's, a process keeps the groups it began with, and this daemon outlives the projects that started it.
//! One that is shut out runs nothing and never will. So when a project asks that may open the socket itself, this daemon
//! ends, and the project starts the next one, which has its groups.
//!
//! A project that may not open it either is answered, with why: the daemon it would start would be shut out as well.

use crate::Daemon;
use std::path::Path;

/// Whether the engine's socket at `socket` is there, and not for this process to open.
fn shut_out(socket: &Path) -> bool {
    socket.exists() && !doze_os::privilege::may_open(socket)
}

/// Whether this process may open the engine's socket of the doze home `home`: what a project says as it asks
/// (`ShareAsk::opens_engine`).
pub(super) fn opens_engine(home: &Path) -> bool {
    doze_os::privilege::may_open(&crate::container::engine_socket(home))
}

/// This daemon ends when it is shut out and the asker is not. Whether it does.
pub(super) fn makes_room(d: &Daemon, asker_opens_it: bool) -> bool {
    let ends =
        asker_opens_it && shut_out(&crate::container::engine_socket(&d.engine().stack().home));
    if ends {
        crate::say::say(format_args!(
            "this daemon was started before its login could reach the containers engine; it ends, and the next one can"
        ));
        d.closes();
    }
    ends
}

#[cfg(all(test, unix))]
#[path = "login_tests.rs"]
mod tests;
