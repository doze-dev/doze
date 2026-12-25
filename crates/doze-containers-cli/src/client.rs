//! A database's own client, run in its container (`doze connect` on a machine that has none): the image most often has
//! the client in the version that fits its server.

use crate::{Globals, Invocation, Io, Problem};
use std::collections::BTreeMap;

/// The client of a container and how it signs in there.
#[derive(Debug, Clone, Copy)]
pub struct ClientInside<'a> {
    /// The container, by its name in the engine.
    pub container: &'a str,
    /// The client's names, the best first: the first one the image has is run.
    pub programs: &'a [&'a str],
    pub args: &'a [String],
    /// Its variables, the password among them: given to the command alone, never written on a command line.
    pub env: &'a BTreeMap<String, String>,
}

/// What came of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientRan {
    /// It ran, and ended with this code.
    Exited(u8),
    /// The image has none of the programs.
    NoClient,
}

/// Runs `what` as `exec` does, on this run's terminal when it has one at both ends, else with its input and output as
/// they are. `found` is told which program, before that one has the terminal.
///
/// # Errors
/// The engine does not answer, or refuses.
#[cfg(unix)]
pub fn client_inside(
    what: &ClientInside<'_>,
    globals: &Globals,
    inv: &Invocation,
    io: &mut Io<'_>,
    found: &mut dyn FnMut(&mut Io<'_>, &str),
) -> Result<ClientRan, Problem> {
    // What the client prints is what was asked for, however little doze itself is to say.
    let globals = Globals {
        quiet: false,
        ..*globals
    };
    let mode = crate::out::Mode::new(None, &globals, io);
    let mode = &mode;
    crate::cmd::client_inside(&mut crate::cmd::Run { io, mode, inv }, what, found)
}

/// [`client_inside`] where the engine does not run on this machine itself.
///
/// # Errors
/// Always: it says where the engine runs.
#[cfg(not(unix))]
pub fn client_inside(
    _what: &ClientInside<'_>,
    _globals: &Globals,
    inv: &Invocation,
    _io: &mut Io<'_>,
    _found: &mut dyn FnMut(&mut Io<'_>, &str),
) -> Result<ClientRan, Problem> {
    Err(doze_containers_view::problem::windows(inv))
}
