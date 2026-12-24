//! Where the containers engine's client does not build (Windows): no container runs, so nothing runs in one.

use crate::share::inside::Ended;
use std::path::Path;
use std::time::Duration;

/// Refused: the engine runs on macOS and Linux.
///
/// # Errors
/// Always.
pub fn run(
    _socket: &Path,
    _container: &str,
    _command: &str,
    _env: Vec<String>,
    _limit: Duration,
) -> Result<(), Ended> {
    Err(Ended::Cut("containers run on macOS and Linux".into()))
}
