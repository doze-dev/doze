//! The engine release doze is pinned to (`packaging/containers-engine.pin`: `engine X.Y.Z`, then that release's own
//! `SHA256SUMS` lines), fetched for `cargo xtask app-bundle --engine-pin`: the macOS tarball of doze-containers'
//! `engine/vX.Y.Z`, checked against the pinned sha256, unpacked, and its `libexec/doze-containers` handed to
//! [`crate::app_containers::add`] as the set (which checks every file against the set's manifest). The release's
//! version must be the pin's, and a release's set is never a developer's (`"dirty": false`).
//!
//! The download is `curl` and the unpacking `tar` (xtask has no dependencies); both are on every Mac and runner.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::engine_manifest::{Written, sha256};

/// Where doze-containers' releases are; `DOZE_ENGINE_RELEASES` points elsewhere (a mirror, or a `file://` folder for
/// a test).
const RELEASES: &str = "https://github.com/doze-dev/doze-containers/releases/download";

/// The pin, read.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Pin {
    pub(crate) version: String,
    sums: String,
}

impl Pin {
    pub(crate) fn parse(text: &str) -> Result<Pin, String> {
        let mut lines = text.lines().filter(|l| !l.trim().is_empty());
        let version = lines
            .next()
            .and_then(|l| l.strip_prefix("engine "))
            .map(str::trim)
            .filter(|v| !v.is_empty() && !v.contains(char::is_whitespace))
            .ok_or("packaging/containers-engine.pin does not start with `engine X.Y.Z`")?;
        Ok(Pin {
            version: version.to_owned(),
            sums: lines.map(|l| format!("{l}\n")).collect(),
        })
    }

    /// The macOS tarball's name in the release.
    pub(crate) fn darwin_tarball(&self) -> String {
        format!("doze-containers-{}-darwin-arm64.tar.gz", self.version)
    }

    /// The pinned sha256 of `file`: `<sha256>  <file>` or `<sha256> *<file>`.
    pub(crate) fn sha256(&self, file: &str) -> Option<&str> {
        self.sums.lines().find_map(|l| {
            let (sha, name) = l.split_once(' ')?;
            let name = name.strip_prefix(' ').or_else(|| name.strip_prefix('*'))?;
            (name == file && sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
                .then_some(sha)
        })
    }
}

/// `cargo xtask engine-pin`: the pinned release's macOS engine set, fetched and checked into `<target>/engine-pin`;
/// its directory on standard output (the release puts it beside `doze` in the macOS tarball).
pub(crate) fn run() -> std::process::ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let cache = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| root.join("target"), PathBuf::from)
        .join("engine-pin");
    match read(&root).and_then(|pin| fetch(&pin, &cache, &releases())) {
        Ok(set) => {
            println!("{}", set.display());
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("engine-pin: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// The pin in the workspace.
pub(crate) fn read(root: &Path) -> Result<Pin, String> {
    let path = root.join("packaging/containers-engine.pin");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Pin::parse(&text)
}

/// Where releases are: `DOZE_ENGINE_RELEASES`, else doze-containers' own.
pub(crate) fn releases() -> String {
    std::env::var("DOZE_ENGINE_RELEASES").unwrap_or_else(|_| RELEASES.to_owned())
}

/// Downloads from `base` (or finds in `cache`) the pinned release's macOS tarball, checks it, unpacks it into
/// `cache`, and gives the set's directory. A tarball already in `cache` is used only if its sha256 is the pinned one.
pub(crate) fn fetch(pin: &Pin, cache: &Path, base: &str) -> Result<PathBuf, String> {
    let name = pin.darwin_tarball();
    let want = pin.sha256(&name).ok_or_else(|| {
        format!(
            "packaging/containers-engine.pin lists no {name}: a release must not ship without its engine (run `bun \
             tools/engine-pin/engine-pin.ts {}`)",
            pin.version
        )
    })?;
    std::fs::create_dir_all(cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    let tarball = cache.join(&name);
    let cached = std::fs::read(&tarball)
        .ok()
        .map(|b| sha256(&b))
        .transpose()?;
    if cached.as_deref() != Some(want) {
        let url = format!("{base}/engine/v{}/{name}", pin.version);
        crate::app_bundle::sh(
            Command::new("curl")
                .args(["-fsSL", "--retry", "3", "-o"])
                .arg(&tarball)
                .arg(&url),
        )?;
        let got =
            sha256(&std::fs::read(&tarball).map_err(|e| format!("{}: {e}", tarball.display()))?)?;
        if got != want {
            let _ = std::fs::remove_file(&tarball);
            return Err(format!(
                "{url} is not the pinned file (sha256 {got}; the pin says {want}): nothing was bundled"
            ));
        }
    }
    let unpacked = cache.join(format!("doze-containers-{}", pin.version));
    let _ = std::fs::remove_dir_all(&unpacked);
    std::fs::create_dir_all(&unpacked).map_err(|e| format!("{}: {e}", unpacked.display()))?;
    crate::app_bundle::sh(
        Command::new("tar")
            .arg("-xzf")
            .arg(&tarball)
            .arg("-C")
            .arg(&unpacked),
    )?;
    let set = unpacked.join("doze-containers/libexec/doze-containers");
    check_release(&set, pin)?;
    Ok(set)
}

/// The set is the pin's release: its manifest names the pin's version and a clean tree.
fn check_release(set: &Path, pin: &Pin) -> Result<(), String> {
    let path = set.join("manifest.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let written = Written::parse(&text)?;
    if written.engine != pin.version {
        return Err(format!(
            "{} is engine {}, and the pin says {}",
            path.display(),
            written.engine,
            pin.version
        ));
    }
    if written.dirty {
        return Err(format!(
            "{} says it was built from a tree with uncommitted changes: no release carries one",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_pin_is_read_and_its_sums_found_by_exact_name() {
        let a = "a".repeat(64);
        let pin = Pin::parse(&format!(
            "engine 0.1.0\n{a}  doze-containers-0.1.0-darwin-arm64.tar.gz\n{}  doze-containers.rb\n",
            "b".repeat(64)
        ))
        .unwrap();
        assert_eq!(pin.version, "0.1.0");
        assert_eq!(
            pin.darwin_tarball(),
            "doze-containers-0.1.0-darwin-arm64.tar.gz"
        );
        assert_eq!(pin.sha256(&pin.darwin_tarball()), Some(a.as_str()));
        assert_eq!(pin.sha256("arm64.tar.gz"), None);
        assert!(Pin::parse("0.1.0\n").is_err());
    }

    /// The workspace's pin names its release's macOS tarball: a release cannot be cut with an engine-less pin.
    #[test]
    fn the_workspaces_pin_lists_the_tarball_doze_app_bundles() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let pin = read(&root).unwrap();
        assert!(pin.sha256(&pin.darwin_tarball()).is_some(), "{pin:?}");
    }

    #[test]
    fn a_tarball_that_is_not_the_pinned_one_is_refused_and_not_kept() {
        let dir = std::env::temp_dir().join(format!("xtask-pin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let releases = dir.join("releases/engine/v0.1.0");
        std::fs::create_dir_all(&releases).unwrap();
        std::fs::write(
            releases.join("doze-containers-0.1.0-darwin-arm64.tar.gz"),
            b"not it",
        )
        .unwrap();
        let pin = Pin::parse(&format!(
            "engine 0.1.0\n{}  doze-containers-0.1.0-darwin-arm64.tar.gz\n",
            "0".repeat(64)
        ))
        .unwrap();
        let url = format!("file://{}", dir.join("releases").display());
        let got = fetch(&pin, &dir.join("cache"), &url);
        assert!(got.unwrap_err().contains("is not the pinned file"));
        assert!(
            !dir.join("cache/doze-containers-0.1.0-darwin-arm64.tar.gz")
                .exists()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
