//! `doze __container` where the engine's client does not build (Windows): it says so.

use std::path::Path;

/// The word `doze` is run with for it.
pub const ARG: &str = "__container";

/// The arguments after the program for container `name`.
pub fn args(socket: &Path, name: &str, grace: u32) -> Vec<String> {
    vec![
        ARG.into(),
        "--socket".into(),
        socket.to_string_lossy().into_owned(),
        "--container".into(),
        name.into(),
        "--grace".into(),
        grace.to_string(),
    ]
}

/// Says why not; exit 1.
#[allow(clippy::print_stderr)] // WHY: its stderr is the container's log in the stack
pub fn main(_args: &[String]) -> u8 {
    eprintln!("doze: containers run on macOS and Linux");
    1
}
