//! Where the containers engine's client does not build (Windows): a container block is said to need macOS or Linux.

use super::first_start::FirstStart;
use super::request::Want;
use super::usage::Sampled;
use std::collections::BTreeMap;
use std::path::Path;

const NOT_HERE: &str = "containers run on macOS and Linux";

/// Whether an image for another platform does: nothing is pulled here.
#[derive(Debug, Default)]
pub struct AnyDoes;

/// What a ready container is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub id: String,
    pub private: super::request::Private,
}

/// A connection to the engine: there is never one here.
#[derive(Debug)]
pub enum Client {}

impl Client {
    /// Nothing is asked, so nothing is given up.
    pub fn give_up_at(&mut self, _at: std::time::Instant) {
        match *self {}
    }
}

/// Refused: no engine answers here.
pub fn connect_within(_socket: &Path, _limit: std::time::Duration) -> Result<Client, String> {
    Err(NOT_HERE.into())
}

/// Nothing was asked.
pub(crate) fn not_in_time(_socket: &Path, _within: std::time::Duration) -> String {
    NOT_HERE.into()
}

/// Nothing runs that could be silent.
pub(crate) fn silent(_socket: &Path, _limit: std::time::Duration) -> Option<String> {
    None
}

/// The same.
pub fn inspect(
    _c: &mut Client,
    _name: &str,
) -> Result<Option<doze_containers_proto::control::ContainerView>, String> {
    Err(NOT_HERE.into())
}

/// No container ever ran here.
pub(crate) fn find(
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
    _any: &AnyDoes,
) -> Result<Prepared, String> {
    Err(format!(
        "container {}: containers run on macOS and Linux; on Windows set enabled = false on it",
        want.block
    ))
}

pub(super) fn is_its(
    _socket: &Path,
    _want: &Want,
    _v: &doze_containers_proto::control::ContainerView,
    _any: &AnyDoes,
) -> bool {
    false
}

/// Refused, as [`ensure`].
pub fn provide(
    _socket: &Path,
    _want: &Want,
    _told: (&AnyDoes, impl FnMut(String)),
) -> Result<(), String> {
    Err(NOT_HERE.into())
}

/// The same.
pub(super) fn needs_image(_socket: &Path, _want: &Want, _any: &AnyDoes) -> Result<bool, String> {
    Err(NOT_HERE.into())
}

/// Not known: no engine answers here.
pub(super) fn is_gone(_socket: &Path, _id: &str) -> Result<bool, String> {
    Ok(false)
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
pub(super) fn remove(
    _socket: &Path,
    _want: &Want,
    _notes: &Path,
) -> Result<(Option<bool>, Vec<String>), String> {
    Ok((None, Vec::new()))
}

/// The same.
pub(super) fn provide_volumes(
    _socket: &Path,
    _want: &Want,
    _first: &FirstStart,
    _noted: &std::sync::Mutex<super::Volumes>,
) -> Result<(), String> {
    Err(NOT_HERE.into())
}

/// Not known: no engine answers here.
pub(super) fn unseen(
    _socket: &Path,
    _want: &Want,
    _limit: std::time::Duration,
) -> Result<Option<super::GoesAway>, String> {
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

/// Nothing runs here.
pub(super) fn ran(_socket: &Path, _want: &Want) -> Result<super::first_start::Ran, String> {
    Err(NOT_HERE.into())
}

/// The same.
pub(crate) fn is_up(_v: &doze_containers_proto::control::ContainerView) -> bool {
    false
}

/// The same.
pub(crate) fn stop_if(
    _socket: &Path,
    _name: &str,
    _grace_secs: Option<u32>,
    _is_its: impl Fn(&doze_containers_proto::control::ContainerView) -> bool,
) -> Result<(), String> {
    Ok(())
}

/// Nothing to stop: no container runs here.
pub(super) fn kill_if(
    _socket: &Path,
    _name: &str,
    _is_its: impl Fn(&doze_containers_proto::control::ContainerView) -> bool,
) -> Result<(), String> {
    Ok(())
}

/// Nothing of it runs here.
pub fn stop_if_up(_socket: &Path, _name: &str) -> Result<(), String> {
    Ok(())
}
