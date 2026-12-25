//! Where the containers engine's client does not build (Windows): a container block is said to need macOS or Linux.

use super::first_start::FirstStart;
use super::request::Want;
use super::usage::Sampled;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a ready container is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub id: String,
    pub private_port: Option<u16>,
}

/// The engine's control socket under doze's home.
pub fn socket(home: &Path) -> PathBuf {
    let dirs = doze_containers_client::dirs::Dirs::under(home, &std::env::temp_dir());
    doze_containers_client::socket(&dirs.run)
}

/// No container ever ran here.
pub(super) fn find(
    _socket: &Path,
    _want: &Want,
    _limit: std::time::Duration,
) -> Result<super::reset::Has, String> {
    Ok(super::reset::Has::default())
}

/// The same.
pub(super) fn found(
    _socket: &Path,
    _want: &Want,
) -> Result<Option<doze_containers_proto::control::ContainerView>, String> {
    Ok(None)
}

/// Refused: the engine runs on macOS and Linux.
pub fn ensure(
    _socket: &Path,
    want: &Want,
    _first: &FirstStart,
    _noted: &std::sync::Mutex<super::Volumes>,
) -> Result<Prepared, String> {
    Err(format!(
        "container {}: containers run on macOS and Linux; on Windows set enabled = false on it",
        want.block
    ))
}

/// Refused, as [`ensure`].
pub fn provide(_socket: &Path, _want: &Want) -> Result<(), String> {
    Err("containers run on macOS and Linux".into())
}

/// The same.
pub(super) fn needs_image(socket: &Path, want: &Want) -> Result<bool, String> {
    provide(socket, want).map(|()| false)
}

/// Not known: no engine answers here.
pub(super) fn is_gone(_socket: &Path, _id: &str) -> bool {
    false
}

/// No container, so no data.
pub fn data_of(
    _socket: &Path,
    _name: &str,
    _known: Option<(String, String)>,
) -> Result<(String, String), String> {
    Err("containers run on macOS and Linux".into())
}

/// Nothing to remove: there is no container.
pub(super) fn remove(_socket: &Path, _want: &Want, _notes: &Path) -> Result<Vec<String>, String> {
    Ok(Vec::new())
}

/// Refused, as [`ensure`].
pub fn provide(_socket: &Path, _want: &Want) -> Result<(), String> {
    Err("containers run on macOS and Linux".into())
}

/// The same.
pub(super) fn provide_volumes(
    socket: &Path,
    want: &Want,
    _first: &FirstStart,
    _noted: &std::sync::Mutex<super::Volumes>,
) -> Result<(), String> {
    provide(socket, want)
}

/// Not known: no engine answers here.
pub(super) fn unseen(
    _socket: &Path,
    _want: &Want,
    _limit: std::time::Duration,
) -> Result<Option<Vec<doze_config::Unseen>>, String> {
    Err("containers run on macOS and Linux".into())
}

/// Not known: no engine answers here.
pub fn volume_id(_socket: &Path, _name: &str) -> Option<String> {
    None
}

/// Not known: no engine answers here.
pub fn usage(_socket: &Path) -> Option<BTreeMap<String, Sampled>> {
    None
}

/// Nothing to stop: no container runs here.
pub fn stop_if_up(_socket: &Path, _name: &str) -> Result<(), String> {
    Ok(())
}
