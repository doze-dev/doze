//! One published archive into the cache: downloaded, checked against the lock's pin when there is one, else against
//! what the index or the manifest says (its checksum, and its signature when there is a key), and unpacked, by one
//! process at a time. A module's build and a service's `download` both arrive this way.

use crate::archive;
use crate::http::{self, ARCHIVE_LIMIT, Failure};
use crate::registry::signed;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long one archive may take.
pub const DOWNLOAD_BUDGET: Duration = Duration::from_secs(600);

/// An absolute artifact URL as a manifest at `base` gives it: a `file://` one only from a manifest that is itself on
/// this machine (F1 audit 3, minor 3: a remote, unsigned manifest must not make doze read local files).
pub(crate) fn local_only_from_local(url: &str, base: &str) -> Result<String, String> {
    if url.starts_with("file://") && base.contains("://") && !base.starts_with("file://") {
        return Err(format!(
            "refusing {url}: a manifest from {base} may not point at a file on this machine"
        ));
    }
    Ok(url.to_string())
}

/// What a download is checked against.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Want<'a> {
    /// Lowercase hex from the manifest or index.
    pub(crate) manifest_sha: &'a str,
    pub(crate) sig: &'a str,
    /// `sha256:<hex>` from the lock: when set, it decides.
    pub(crate) expected: Option<&'a str>,
    pub(crate) key: Option<&'a ed25519_dalek::VerifyingKey>,
}

pub(crate) fn said(f: &Failure) -> String {
    match f {
        Failure::Unreachable(why) => why.clone(),
        Failure::Status(s) => format!("answered {s}"),
    }
}

/// A cached build, unless the lock pins another archive. What a child killed mid-unpack left beside it is swept when
/// nobody holds the build's lock (F1 audit 3: not only when the build is fetched again).
pub(crate) fn cached(
    content: &Path,
    what: &str,
    expected: Option<&str>,
) -> Result<(PathBuf, String), String> {
    if let Ok(Some(_held)) = doze_os::fs::try_lock(&lock_path(content)) {
        archive::clear_tmps(content);
    }
    cached_held(content, what, expected)
}

/// [`cached`], for a caller that holds the build's lock already.
fn cached_held(
    content: &Path,
    what: &str,
    expected: Option<&str>,
) -> Result<(PathBuf, String), String> {
    let digest = archive::recorded_sha(content).unwrap_or_default();
    if let Some(want) = expected.filter(|w| !digest.is_empty() && *w != digest) {
        return Err(format!(
            "cached {what} is {digest} but the lock pins {want} — remove {} to fetch it again",
            content.display()
        ));
    }
    Ok((content.join("bin"), digest))
}

/// Downloads, verifies (lock pin first, else manifest checksum; and the signature when there is a key), unpacks.
/// Parallel `__fetch` children may fill the same build: each takes the build's file lock (`<content>.lock`) first,
/// and one that finds the build there once it holds the lock takes it as cached.
pub(crate) fn download(
    url: &str,
    content: &Path,
    what: &str,
    want: &Want<'_>,
) -> Result<(PathBuf, String), String> {
    let _held = lock_build(content)?;
    if archive::has_files(&content.join("bin")) {
        archive::clear_tmps(content);
        return cached_held(content, what, want.expected);
    }
    let bytes = http::get_up_to(url, DOWNLOAD_BUDGET, ARCHIVE_LIMIT)
        .map_err(|f| format!("downloading {url}: {}", said(&f)))?;
    let got = signed::sha256_hex(&bytes);
    let digest = format!("sha256:{got}");
    match want.expected {
        Some(pin) if pin != digest => {
            return Err(format!(
                "checksum mismatch for {what}: locked {pin}, got {digest}"
            ));
        }
        Some(_) => {}
        None if want.manifest_sha.is_empty() => {
            return Err(format!("no checksum available to verify {what}"));
        }
        None if !want.manifest_sha.eq_ignore_ascii_case(&got) => {
            return Err(format!(
                "checksum mismatch for {what}: manifest {}, got {got}",
                want.manifest_sha
            ));
        }
        None => {}
    }
    if let Some(key) = want.key {
        signed::verify_hex(key, &got, want.sig)
            .map_err(|r| format!("signature check failed for {what}: {r}"))?;
    }
    let bin = archive::unpack(&bytes, content, &digest)?;
    Ok((bin, digest))
}

/// The cross-process lock on one cache build, held while it is checked, downloaded and unpacked.
pub(crate) fn lock_build(content: &Path) -> Result<doze_os::fs::Lock, String> {
    let path = lock_path(content);
    if let Some(parent) = path.parent() {
        doze_os::fs::create_private(parent)
            .map_err(|e| format!("creating {}: {e}", parent.display()))?;
    }
    doze_os::fs::lock(&path).map_err(|e| format!("locking {}: {e}", path.display()))
}

fn lock_path(content: &Path) -> PathBuf {
    let mut name = content.as_os_str().to_owned();
    name.push(".lock");
    PathBuf::from(name)
}

#[cfg(test)]
#[path = "verified_tests.rs"]
mod tests;
