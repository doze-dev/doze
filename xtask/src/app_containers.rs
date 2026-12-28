//! `cargo xtask app-bundle --containers DIR`: the Doze Containers engine inside Doze.app, from an asset set that
//! `cargo xtask containers-assets --only kernel,agent,helper,daemon` built (doze-containers' docs/port/containers/PACKAGING.md).
//!
//! ```text
//! Contents/Helpers/doze-containerd             the daemon     } code, where Apple puts helper tools, sealed by the
//! Contents/Helpers/doze-vmm                    the VM helper  } bundle's signature as nested code
//! Contents/Resources/containers/Image          the kernel     } data, sealed by the bundle's signature as resources
//! Contents/Resources/containers/initramfs.cpio the agent      }
//! Contents/Resources/containers/manifest.json  the set's manifest, unchanged
//! Contents/Resources/containers/doze-containerd -> ../../Helpers/doze-containerd
//! Contents/Resources/containers/doze-vmm         -> ../../Helpers/doze-vmm
//! ```
//!
//! An engine up to 0.1.10 has its daemon under the name `doze-containersd`, and goes in under it.
//!
//! The two links make `Contents/Resources/containers` a whole asset set (what the daemon's `--assets` takes, its
//! manifest check passing through them), and the one directory `doze containers install` copies, links followed,
//! into `<home>/containers/engine/<engine>-<commit>/` (PACKAGING.md, "The engine copy").
//!
//! The programs are copied as the set has them and never signed here: `containers-assets` signed them before it
//! wrote the manifest, so the sizes the daemon checks hold. Here the set is checked against its manifest (every
//! byte, by sha256), and after the bundle is signed, the programs' signatures against the bundle's: valid, signers
//! that go together ([`go_together`]), the hardened runtime, and the virtualization entitlement on the helper only.

use std::path::Path;
use std::process::Command;

use crate::engine_manifest::{Written, sha256};

/// Where a set has its daemon: the very file the installed programs find it by.
#[path = "../../crates/doze-containers-client/src/launchd/daemon.rs"]
#[allow(dead_code, unreachable_pub)]
// WHY: the file is the SDK's, public there, and its older name is for the installer
mod daemon;

/// The set's programs (into `Contents/Helpers`, linked from the set's directory), its daemon under the name `dir` has it.
fn programs(dir: &Path) -> [String; 2] {
    let daemon = daemon::daemon_in(dir);
    let name = daemon.file_name().unwrap_or_default();
    [name.to_string_lossy().into_owned(), "doze-vmm".to_owned()]
}

/// The set's data.
const DATA: [&str; 2] = ["Image", "initramfs.cpio"];
/// The only entitlement any program of the engine carries, and only the helper.
const VIRTUALIZATION: &str = "com.apple.security.virtualization";

/// Copies the set in `set` into `app`. `release` (a Developer ID signs this bundle) refuses a set built from a tree
/// with uncommitted changes: a shipped set is reproducible from the commit its manifest names.
pub(crate) fn add(app: &Path, set: &Path, release: bool) -> Result<(), String> {
    let manifest = std::fs::read_to_string(set.join("manifest.json"))
        .map_err(|e| format!("{}: {e}", set.join("manifest.json").display()))?;
    let written = Written::parse(&manifest)?;
    if release && written.dirty {
        return Err(format!(
            "{} was built from a tree with uncommitted changes (commit {}); a signed bundle carries a set built \
             from a clean tree",
            set.display(),
            written.commit
        ));
    }
    let programs = programs(set);
    for name in programs.iter().map(String::as_str).chain(DATA) {
        let Some((bytes, sha)) = written.file(name) else {
            return Err(format!(
                "{} names no {name}: build the whole engine with `cargo xtask containers-assets --only \
                 kernel,agent,helper,daemon`",
                set.display()
            ));
        };
        let path = set.join(name);
        let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if data.len() as u64 != bytes || sha256(&data)? != sha {
            return Err(format!(
                "{} is not the file the manifest names ({bytes} B, sha256 {sha}): it changed after the set was \
                 built (signed again?); build the set again",
                path.display()
            ));
        }
    }
    let (helpers, resources) = (
        app.join("Contents/Helpers"),
        app.join("Contents/Resources/containers"),
    );
    for dir in [&helpers, &resources] {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    for name in &programs {
        copy(&set.join(name), &helpers.join(name))?;
        link(&format!("../../Helpers/{name}"), &resources.join(name))?;
    }
    for name in DATA.iter().chain(&["manifest.json"]) {
        copy(&set.join(name), &resources.join(name))?;
    }
    println!(
        "app-bundle: the engine {} (commit {}{}) from {}",
        written.engine,
        written.commit.get(..12).unwrap_or(&written.commit),
        if written.dirty { ", dirty" } else { "" },
        set.display()
    );
    Ok(())
}

/// `std::fs::copy`: an APFS clone where it can be, permissions kept.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| format!("{} -> {}: {e}", from.display(), to.display()))
}

#[cfg(unix)]
fn link(target: &str, at: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(target, at).map_err(|e| format!("{}: {e}", at.display()))
}

#[cfg(not(unix))]
fn link(_: &str, _: &Path) -> Result<(), String> {
    Err("Doze.app is a macOS bundle".into())
}

/// After the bundle is signed (and before it is notarised): each program of the engine is validly signed, by a
/// signer that goes with the app's ([`go_together`]), with the hardened runtime, and only the helper has
/// the virtualization entitlement. Nothing to check in a bundle without the engine.
pub(crate) fn check_signed(app: &Path) -> Result<(), String> {
    let helpers = app.join("Contents/Helpers");
    if !daemon::daemon_in(&helpers).exists() {
        return Ok(());
    }
    let ours = signature(&app.join("Contents/MacOS/doze-app"))?.team;
    let mut engine = Vec::new();
    for name in programs(&helpers) {
        let path = helpers.join(&name);
        let out = Command::new("codesign")
            .args(["--verify", "--strict"])
            .arg(&path)
            .output()
            .map_err(|e| format!("codesign: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "{}: {}",
                path.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let sig = signature(&path)?;
        engine.push((name.clone(), sig.team));
        if !sig.runtime {
            return Err(format!(
                "{name} is signed without the hardened runtime (notarisation refuses it): build the set again"
            ));
        }
        let entitled = entitlements(&path)?.contains(VIRTUALIZATION);
        if entitled != (name == "doze-vmm") {
            return Err(format!(
                "{name} {} the virtualization entitlement; only doze-vmm may have it",
                if entitled { "has" } else { "lacks" }
            ));
        }
    }
    go_together(ours.as_deref(), &engine)
}

/// Whether the `engine`'s programs, each with the team that signed it, may be in an app that the team `app` signed
/// (`None`: ad hoc). All of the engine has one signer. A signed app takes only an engine of its own team, or Apple
/// refuses to notarise it. An app that is signed ad hoc is for this computer alone (a local build, the preview), and
/// takes a released engine as it is, signed by whoever released it.
fn go_together(app: Option<&str>, engine: &[(String, Option<String>)]) -> Result<(), String> {
    let said = |team: Option<&str>| team.unwrap_or("nobody (ad hoc)").to_owned();
    let mut signers = engine.iter().map(|(name, team)| (name, team.as_deref()));
    let Some((first, team)) = signers.next() else {
        return Ok(());
    };
    if let Some((other, its)) = signers.find(|(_, its)| *its != team) {
        return Err(format!(
            "{first} is signed by {} and {other} by {}: they are not of one build",
            said(team),
            said(its)
        ));
    }
    if app.is_some() && team != app {
        return Err(format!(
            "the engine is signed by {} and the app by {}: a signed app needs an engine of the same Developer ID",
            said(team),
            said(app)
        ));
    }
    Ok(())
}

/// What `codesign -dv` says of a program's signature that matters here.
#[derive(Debug, PartialEq, Eq)]
struct Signature {
    /// The team identifier; `None` for an ad hoc signature.
    team: Option<String>,
    /// Signed with the hardened runtime.
    runtime: bool,
}

fn signature(path: &Path) -> Result<Signature, String> {
    let out = Command::new("codesign")
        .args(["-d", "--verbose=2"])
        .arg(path)
        .output()
        .map_err(|e| format!("codesign: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{} is not signed: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    // codesign -d writes its description to standard error.
    Ok(read_signature(&String::from_utf8_lossy(&out.stderr)))
}

fn read_signature(text: &str) -> Signature {
    let team = text
        .lines()
        .find_map(|l| l.strip_prefix("TeamIdentifier="))
        .map(str::trim)
        .filter(|t| *t != "not set")
        .map(str::to_owned);
    // `CodeDirectory v=20500 size=… flags=0x10002(adhoc,runtime) hashes=…`
    let runtime = text.lines().any(|l| {
        l.starts_with("CodeDirectory ")
            && l.split_whitespace()
                .find_map(|w| w.strip_prefix("flags="))
                .and_then(|f| f.split_once('('))
                .is_some_and(|(_, names)| {
                    names
                        .trim_end_matches(')')
                        .split(',')
                        .any(|n| n == "runtime")
                })
    });
    Signature { team, runtime }
}

fn entitlements(path: &Path) -> Result<String, String> {
    let out = Command::new("codesign")
        .args(["-d", "--entitlements", "-", "--xml"])
        .arg(path)
        .output()
        .map_err(|e| format!("codesign: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A set as `containers-assets` writes one, with stand-in files.
    #[allow(clippy::unwrap_used)] // WHY: a test
    fn fake_set(root: &Path, dirty: bool, daemon: Option<&str>) -> std::path::PathBuf {
        let set = root.join("set");
        std::fs::create_dir_all(&set).unwrap();
        let mut files = Vec::new();
        let whole = [("Image", 30), ("initramfs.cpio", 20), ("doze-vmm", 10)];
        for (name, bytes) in whole.into_iter().chain(daemon.map(|name| (name, 40))) {
            std::fs::write(set.join(name), vec![7u8; bytes]).unwrap();
            let sha = sha256(&vec![7u8; bytes]).unwrap();
            files.push(format!(
                "    \"{name}\": {{\"bytes\": {bytes}, \"sha256\": \"{sha}\"}}"
            ));
        }
        let manifest = format!(
            "{{\n  \"format\": 1,\n  \"engine\": \"0.0.0\",\n  \"commit\": \"c0ffee0123456789\",\n  \"dirty\": {dirty},\n  \"guest_proto\": 2,\n  \"files\": {{\n{}\n  }}\n}}\n",
            files.join(",\n")
        );
        std::fs::write(set.join("manifest.json"), manifest).unwrap();
        set
    }

    #[test]
    #[allow(clippy::unwrap_used)] // WHY: a test
    fn the_set_goes_in_as_helpers_and_resources_with_links_that_make_one_asset_directory() {
        for daemon in ["doze-containerd", "doze-containersd"] {
            the_set_goes_in(daemon);
        }
    }

    #[allow(clippy::unwrap_used)] // WHY: a test
    fn the_set_goes_in(daemon: &str) {
        let root = std::env::temp_dir().join(format!("xtask-appc-{daemon}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let set = fake_set(&root, false, Some(daemon));
        let app = root.join("Doze.app");
        add(&app, &set, true).unwrap();
        let res = app.join("Contents/Resources/containers");
        for name in [daemon, "doze-vmm"] {
            assert_eq!(
                std::fs::read(app.join("Contents/Helpers").join(name)).unwrap(),
                std::fs::read(set.join(name)).unwrap()
            );
            assert!(
                res.join(name)
                    .symlink_metadata()
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            // Followed, the link is the program: the daemon's size check and `doze containers install` see the file.
            assert_eq!(
                std::fs::metadata(res.join(name)).unwrap().len(),
                std::fs::metadata(set.join(name)).unwrap().len()
            );
        }
        for name in ["Image", "initramfs.cpio", "manifest.json"] {
            assert!(res.join(name).symlink_metadata().unwrap().is_file());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    #[allow(clippy::unwrap_used)] // WHY: a test
    fn a_changed_file_a_part_set_or_a_dirty_set_for_release_is_refused() {
        let root = std::env::temp_dir().join(format!("xtask-appc-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let set = fake_set(&root, true, Some("doze-containerd"));
        // Dirty: fine for a dev bundle, refused for a signed one.
        assert!(add(&root.join("dev/Doze.app"), &set, false).is_ok());
        assert!(
            add(&root.join("rel/Doze.app"), &set, true)
                .unwrap_err()
                .contains("uncommitted")
        );
        // The same size, other bytes: what re-signing in place can leave. The sha256 catches it.
        std::fs::write(set.join("doze-vmm"), vec![8u8; 10]).unwrap();
        assert!(
            add(&root.join("a/Doze.app"), &set, false)
                .unwrap_err()
                .contains("changed after")
        );
        // A set without the daemon (the default `containers-assets` set).
        let part = fake_set(&root.join("part"), false, None);
        assert!(
            add(&root.join("b/Doze.app"), &part, false)
                .unwrap_err()
                .contains("names no doze-containerd")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_signed_app_takes_only_its_teams_engine_and_a_local_one_any() {
        let (us, them) = (Some("AB12CD34EF"), Some("ZZ99ZZ99ZZ"));
        for (app, daemon, helper, fine) in [
            (None, None, None, true),
            (None, us, us, true),
            (us, us, us, true),
            (us, None, None, false),
            (us, them, them, false),
            (None, us, None, false),
            (None, us, them, false),
            (us, us, None, false),
        ] {
            let engine = [("doze-containerd", daemon), ("doze-vmm", helper)]
                .map(|(name, team)| (name.to_owned(), team.map(str::to_owned)));
            let said = go_together(app, &engine);
            assert_eq!(
                said.is_ok(),
                fine,
                "{app:?} {daemon:?} {helper:?}: {said:?}"
            );
        }
    }

    #[test]
    fn a_signature_is_read_from_codesigns_words() {
        let adhoc = "Executable=/x/doze-vmm\nIdentifier=dev.doze.containers.vmm\nFormat=Mach-O thin (arm64)\n\
                     CodeDirectory v=20500 size=1234 flags=0x10002(adhoc,runtime) hashes=30+7 location=embedded\n\
                     Signature=adhoc\nTeamIdentifier=not set\n";
        assert_eq!(
            read_signature(adhoc),
            Signature {
                team: None,
                runtime: true
            }
        );
        let id = "CodeDirectory v=20500 size=1 flags=0x10000(runtime) hashes=1+1 location=embedded\n\
                  Authority=Developer ID Application: Doze (AB12CD34EF)\nTeamIdentifier=AB12CD34EF\n";
        assert_eq!(
            read_signature(id),
            Signature {
                team: Some("AB12CD34EF".into()),
                runtime: true
            }
        );
        let plain = "CodeDirectory v=20400 size=1 flags=0x2(adhoc) hashes=1+1 location=embedded\nTeamIdentifier=not set\n";
        assert_eq!(
            read_signature(plain),
            Signature {
                team: None,
                runtime: false
            }
        );
    }
}
