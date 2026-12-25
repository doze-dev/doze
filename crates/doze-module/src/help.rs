//! What every module would write for itself: resolving a version against the lock and the host's mirror, settings
//! pass-through, an empty data folder, a connection to the running engine, an object's hash.

use crate::module::{Cx, Result};
use doze_module_proto::msg::error::{Error, ErrorKind};
use doze_module_proto::msg::instance::{Address, Instance, Toolchain};
use doze_module_proto::msg::run::{Pin, Provisioned, Resolved};
use std::collections::BTreeMap;

/// Whether `version` names an exact build: at least `dots` dots ("8.1.8" with 2; "16.14" with 1).
pub fn is_exact(version: &str, dots: u8) -> bool {
    version.matches('.').count() >= usize::from(dots)
}

/// The usual `resolve`: `DOZE_<ENGINE>_BINDIR` if set (a developer's own build), else the lock's pin, else an exact
/// version as given, else the major through the host's mirror; then the host makes the build present and verified,
/// and the pin is returned for the lock.
pub async fn resolve_via<S>(
    cx: &Cx<S>,
    pins: &[Pin],
    target: &str,
    exact_dots: u8,
) -> Result<Resolved> {
    let engine = cx.instance.engine.clone();
    let spec = cx.instance.version.clone();
    let env = format!(
        "DOZE_{}_BINDIR",
        engine.to_ascii_uppercase().replace('-', "_")
    );
    if let Some(dir) = std::env::var_os(&env) {
        let toolchain = Toolchain {
            engine,
            full: spec,
            bin_dir: dir.to_string_lossy().into_owned(),
            tools: BTreeMap::new(),
        };
        return Ok(Resolved {
            toolchain,
            pins: Vec::new(),
        });
    }
    let pin = pins.iter().find(|p| p.engine == engine && p.spec == spec);
    let full = match pin {
        Some(p) => p.resolved.clone(),
        None if is_exact(&spec, exact_dots) => spec.clone(),
        None => cx.fetch().resolve_major(&engine, &spec).await?,
    };
    let expected = pin.and_then(|p| p.hashes.get(target)).map(String::as_str);
    let got = cx.fetch().ensure(&engine, &full, target, expected).await?;
    let hashes = BTreeMap::from([(target.to_string(), got.digest)]);
    let pin = Pin {
        engine: engine.clone(),
        spec,
        resolved: full.clone(),
        hashes,
    };
    Ok(Resolved {
        toolchain: Toolchain {
            engine,
            full,
            bin_dir: got.bin_dir,
            tools: BTreeMap::new(),
        },
        pins: vec![pin],
    })
}

/// The user's `settings`, sorted, without the keys doze owns (compared without case: Go module bug 11 compared one way
/// in one place and another way in the other).
pub fn settings<'a>(
    user: &'a BTreeMap<String, String>,
    locked: &[&str],
) -> Vec<(&'a str, &'a str)> {
    user.iter()
        .filter(|(k, _)| !locked.iter().any(|l| l.eq_ignore_ascii_case(k)))
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect()
}

/// An I/O failure as a module error: what was being done to which path, and why it failed.
fn io_error(what: &str, path: &std::path::Path) -> impl FnOnce(std::io::Error) -> Error {
    let what = format!("{what} {}", path.display());
    move |e| Error::new(ErrorKind::Unavailable, format!("{what}: {e}"))
}

/// `provision` for an engine that needs only an empty data directory: made open to this user only,
/// fresh the first time and existing after.
pub fn empty_data_dir(data_dir: &str) -> Result<Provisioned> {
    let dir = std::path::Path::new(data_dir);
    if dir.is_dir() {
        return Ok(Provisioned::Existing);
    }
    doze_os::fs::private_dir(dir).map_err(io_error("creating", dir))?;
    Ok(Provisioned::Fresh)
}

/// A connection to the running engine's main backend, for a module that asks its engine something (an admin
/// action, console numbers). `Unavailable` if it is not running: the console then shows the instance asleep.
pub async fn dial_backend(instance: &Instance) -> Result<doze_os::net::Stream> {
    let Some(granted) = instance.listeners.get(doze_module_proto::network::MAIN) else {
        return Err(Error::new(
            ErrorKind::Unavailable,
            "the instance has no backend granted",
        ));
    };
    let dialed = match &granted.backend {
        Address::Unix(p) => doze_os::net::connect_unix(p).await,
        Address::Tcp(a) => doze_os::net::connect_tcp(a).await,
    };
    dialed.map_err(|e| {
        Error::new(
            ErrorKind::Unavailable,
            format!("the engine is not answering: {e}"),
        )
    })
}

/// A loopback TCP address split into host and port, for engines that take them separately.
pub fn host_port(addr: &str) -> Result<(&str, &str)> {
    addr.rsplit_once(':')
        .filter(|(h, p)| !h.is_empty() && p.parse::<u16>().is_ok())
        .ok_or_else(|| Error::new(ErrorKind::Invalid, format!("{addr:?} is not host:port")))
}

/// An object's hash as the protocol defines it (protocol.md row 15): the first 12 hex digits of the SHA-256 of the
/// canonical CBOR of its declared fields. Pass those fields, in a fixed order; the same declaration always hashes the
/// same, and any change to it changes the hash, which is how `doze plan` sees an object needs converging.
pub fn object_hash<T: minicbor::Encode<()>>(declared: &T) -> String {
    use sha2::Digest;
    let bytes = minicbor::to_vec(declared).unwrap_or_default();
    let digest = hex::encode(sha2::Sha256::digest(&bytes));
    digest.get(..12).unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_settings_are_dropped_whatever_their_case() {
        let user = BTreeMap::from([
            ("Port".to_string(), "1".to_string()),
            ("work_mem".to_string(), "64MB".to_string()),
        ]);
        assert_eq!(settings(&user, &["port"]), vec![("work_mem", "64MB")]);
        assert!(is_exact("8.1.8", 2) && !is_exact("8.1", 2) && is_exact("16.14", 1));
    }
}
