//! `cargo xtask app-bundle`: Doze.app around the desktop app's binary (the Go app's `build/darwin/bundle.sh`), then
//! signed.
//!
//! ```text
//! cargo xtask app-bundle [--profile release-app] [--out DIR] [--version V] [--id ID] [--name NAME] [--no-scheme]
//!                        [--no-build] [--features F] [--cli PATH] [--engine-pin | --containers DIR]
//! ```
//!
//! - The binary is `doze-app`, built with `--profile` (default `release-app`) unless `--no-build`; `doze` beside it is
//!   a link to it, the CLI the app runs (apps/doze-app/src/own.rs).
//! - `--cli PATH` puts that `doze` (the CLI-only binary, `release-doze`) there instead of the link, signed first and
//!   the same way, so the cask can link it onto the PATH ("Doze.app bundles the Rust `doze` and `doze-app`"; the
//!   release workflow passes it).
//! - `--engine-pin` bundles the containers engine of the release `packaging/containers-engine.pin` names (fetched,
//!   checked against the pinned sha256 and every file against its manifest: `engine_pin.rs`, `app_containers.rs`);
//!   `--containers DIR` bundles a set built by doze-containers' `cargo xtask containers-assets`. A release passes
//!   `--engine-pin`; without either the bundle has no engine.
//! - `Info.plist` comes from `apps/doze-app/bundle/` (LSUIElement: a menu-bar app until a window opens; the `doze://`
//!   scheme unless `--no-scheme`); the icon is the doze mark (`apps/doze-app/assets/brand/doze.svg`) rendered by `sips`
//!   at every size `iconutil` wants.
//! - Signing: with `DOZE_SIGN_ID` (a Developer ID in the keychain) it signs with the hardened runtime and the
//!   entitlements; without it, ad hoc, which is enough to run here. A release's bundle is made ad hoc too, and
//!   `tools/release-mac` signs it again and has Apple notarise it.
//! - `--version` is the release's, `0.3.0` or `0.4.0-beta.1`. Apple's two keys take numbers only, so a beta has `0.4.0`
//!   there and its whole version in `CFBundleGetInfoString`, which Finder shows; the programs inside say it whole.
//! - The identity is `dev.doze.app.dev` unless `--id` says otherwise (a release passes `--id dev.doze.app`), so a
//!   local bundle never takes the installed app's place; `--no-scheme` also leaves the `doze://` scheme out.
//!
//! The bundle is written to `--out` (default `<target>/bundle/Doze.app`); nothing is installed anywhere.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// What to make.
struct Opts {
    profile: String,
    out: Option<PathBuf>,
    version: String,
    id: String,
    name: String,
    scheme: bool,
    build: bool,
    features: Option<String>,
    cli: Option<PathBuf>,
    /// An engine set to bundle (`--containers DIR`), or the pinned release's (`--engine-pin`).
    containers: Option<PathBuf>,
    engine_pin: bool,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        profile: "release-app".into(),
        out: None,
        version: "0.0.0".into(),
        // Not the shipped identity unless asked (`--id dev.doze.app`, as CI does): a local build launched from the target
        // folder must not take the installed app's place with Launch Services.
        id: "dev.doze.app.dev".into(),
        name: "Doze".into(),
        scheme: true,
        build: true,
        features: None,
        cli: None,
        containers: None,
        engine_pin: false,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--profile" => o.profile = value()?,
            "--out" => o.out = Some(PathBuf::from(value()?)),
            "--version" => {
                o.version = value()?;
                if numbers(&o.version).is_none() {
                    return Err(format!(
                        "--version {} is not one to three numbers with dots, with -beta.N after them for a beta",
                        o.version
                    ));
                }
            }
            "--id" => o.id = value()?,
            "--name" => o.name = value()?,
            "--no-scheme" => o.scheme = false,
            "--no-build" => o.build = false,
            "--features" => o.features = Some(value()?),
            "--cli" => o.cli = Some(PathBuf::from(value()?)),
            "--containers" => o.containers = Some(PathBuf::from(value()?)),
            "--engine-pin" => o.engine_pin = true,
            other => return Err(format!("unknown flag {other}")),
        }
    }
    if o.engine_pin && o.containers.is_some() {
        return Err("--engine-pin and --containers each name the engine: give one".into());
    }
    Ok(o)
}

/// The numbers of a version, which is all that Apple's `CFBundleVersion` and `CFBundleShortVersionString` take:
/// `0.4.0` of `0.4.0-beta.1`. `None` for what is not a version (a tag, a commit).
fn numbers(version: &str) -> Option<&str> {
    let whole = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let (core, beta) = version
        .split_once("-beta.")
        .map_or((version, None), |(c, n)| (c, Some(n)));
    (core.split('.').all(whole) && core.split('.').count() <= 3 && beta.is_none_or(whole))
        .then_some(core)
}

pub(crate) fn run(args: &[String]) -> ExitCode {
    match parse(args).and_then(|o| make(&o)) {
        Ok(app) => {
            println!("app-bundle: {}", app.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("app-bundle: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Runs `cmd`, failing with what it printed when it fails.
pub(crate) fn sh(cmd: &mut Command) -> Result<(), String> {
    let out = cmd.output().map_err(|e| format!("{cmd:?}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!(
        "{cmd:?} failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    ))
}

/// The commit the workspace is at (short), with `-dirty` when its tree has changes; `None` outside a git checkout.
fn commit() -> Option<String> {
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(root())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let sha = git(&["rev-parse", "--short=9", "HEAD"]).filter(|s| !s.is_empty())?;
    let dirty =
        git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
    Some(if dirty { format!("{sha}-dirty") } else { sha })
}

/// The workspace root, wherever the task is run from.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root().join("target"), PathBuf::from)
}

fn make(o: &Opts) -> Result<PathBuf, String> {
    if !cfg!(target_os = "macos") {
        return Err("Doze.app is a macOS bundle; run this on a Mac".into());
    }
    if o.build {
        sh(
            Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
                .args(["build", "-p", "doze-app", "--profile", &o.profile])
                .args(o.features.iter().flat_map(|f| ["--features", f.as_str()]))
                // A build that is not a release says which commit it is (`preview · <commit>`), never 0.0.0.
                .envs(commit().map(|c| ("DOZE_COMMIT", c))),
        )?;
    }
    // Cargo's `dev` profile builds into `debug`.
    let dir = if o.profile == "dev" {
        "debug"
    } else {
        o.profile.as_str()
    };
    let bin = target_dir().join(dir).join("doze-app");
    let app = o
        .out
        .clone()
        .unwrap_or_else(|| target_dir().join("bundle"))
        .join(format!("{}.app", o.name));
    replaceable(&app)?;
    let _ = std::fs::remove_dir_all(&app);
    let (macos, res) = (app.join("Contents/MacOS"), app.join("Contents/Resources"));
    for d in [&macos, &res] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::copy(&bin, macos.join("doze-app")).map_err(|e| format!("{}: {e}", bin.display()))?;
    // The CLI the bundle carries: the `doze` of `--cli`, or else a link to the app, which is the whole CLI when run
    // under that name (apps/doze-app/src/own.rs). The app runs it for every doze command, never a `doze` on the PATH.
    // A link and not a copy: the binary is one, so is its size.
    match &o.cli {
        Some(cli) => {
            std::fs::copy(cli, macos.join("doze"))
                .map_err(|e| format!("{}: {e}", cli.display()))?;
        }
        None => link_cli(&macos)?,
    }
    let plist = info_plist(o, &root())?;
    write(&app.join("Contents/Info.plist"), &plist)?;
    write(&app.join("Contents/PkgInfo"), "APPL????")?;
    icon(&res.join("doze.icns"))?;
    sh(Command::new("plutil")
        .arg("-lint")
        .arg(app.join("Contents/Info.plist")))?;
    if let Some(set) = engine_set(o)? {
        crate::app_containers::add(&app, &set, std::env::var_os("DOZE_SIGN_ID").is_some())?;
    }
    sign(&app)?;
    crate::app_containers::check_signed(&app)?;
    Ok(app)
}

/// The engine set to bundle: `--containers DIR` as given, or the pinned release's, fetched and checked into
/// `<target>/engine-pin`. `None`: a bundle without the engine (a developer's).
fn engine_set(o: &Opts) -> Result<Option<PathBuf>, String> {
    if o.engine_pin {
        let pin = crate::engine_pin::read(&root())?;
        return crate::engine_pin::fetch(
            &pin,
            &target_dir().join("engine-pin"),
            &crate::engine_pin::releases(),
        )
        .map(Some);
    }
    Ok(o.containers.clone())
}

/// `Contents/MacOS/doze`, a relative link to `doze-app` beside it.
#[cfg(unix)]
fn link_cli(macos: &Path) -> Result<(), String> {
    let link = macos.join("doze");
    std::os::unix::fs::symlink("doze-app", &link).map_err(|e| format!("{}: {e}", link.display()))
}

#[cfg(not(unix))]
fn link_cli(_: &Path) -> Result<(), String> {
    Err("Doze.app is a macOS bundle".into())
}

/// Only a bundle this task made is replaced: one with `doze-app` inside. Any other (the Go app's Doze.app runs `doze`;
/// an app in /Applications) is refused, so `--out` can never delete an installed app.
fn replaceable(app: &Path) -> Result<(), String> {
    if !app.exists() || app.join("Contents/MacOS/doze-app").is_file() {
        return Ok(());
    }
    Err(format!(
        "{} exists and is not a bundle this task made; not replacing it",
        app.display()
    ))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The Info.plist with the names filled in.
fn info_plist(o: &Opts, root: &Path) -> Result<String, String> {
    let dir = root.join("apps/doze-app/bundle");
    let scheme = if o.scheme {
        read(&dir.join("scheme.plist"))?
    } else {
        String::new()
    };
    Ok(read(&dir.join("Info.plist"))?
        .replace("__SCHEME__", &scheme)
        .replace("__NAME__", &o.name)
        .replace("__ID__", &o.id)
        .replace("__VERSION__", &o.version)
        .replace("__NUMBERS__", numbers(&o.version).unwrap_or("0")))
}

/// The doze mark as an `.icns`: `sips` renders the SVG at each size, `iconutil` packs them.
fn icon(out: &Path) -> Result<(), String> {
    let set = target_dir().join("bundle/doze.iconset");
    let _ = std::fs::remove_dir_all(&set);
    std::fs::create_dir_all(&set).map_err(|e| format!("{}: {e}", set.display()))?;
    for size in [16u32, 32, 128, 256, 512] {
        for (scale, px) in [("", size), ("@2x", size * 2)] {
            let file = set.join(format!("icon_{size}x{size}{scale}.png"));
            sh(Command::new("sips")
                .args(["-s", "format", "png", "-Z", &px.to_string()])
                .arg(root().join("apps/doze-app/assets/brand/doze.svg"))
                .arg("--out")
                .arg(&file))?;
        }
    }
    sh(Command::new("iconutil")
        .args(["-c", "icns", "-o"])
        .arg(out)
        .arg(&set))
}

/// A Developer ID with the hardened runtime when `DOZE_SIGN_ID` is set; ad hoc otherwise. Then the signature is checked.
fn sign(app: &Path) -> Result<(), String> {
    let id = std::env::var("DOZE_SIGN_ID").unwrap_or_default();
    // A second program in Contents/MacOS (the `doze` of `--cli`) is signed before the bundle: codesign refuses a
    // bundle whose nested code is unsigned, and `--deep` is not how Apple wants nested code signed.
    let cli = app.join("Contents/MacOS/doze");
    // The link to the app is not a second program: it is signed as the bundle's own executable.
    let own_file = cli.symlink_metadata().is_ok_and(|m| m.is_file());
    let targets: Vec<&Path> = if own_file {
        vec![cli.as_path(), app]
    } else {
        vec![app]
    };
    if id.is_empty() {
        for t in &targets {
            sh(Command::new("codesign")
                .args(["--force", "--sign", "-"])
                .args(ident(t, app))
                .arg(t))?;
        }
        println!("app-bundle: ad-hoc signed (set DOZE_SIGN_ID for a Developer ID)");
    } else {
        for t in &targets {
            sh(Command::new("codesign")
                .args([
                    "--force",
                    "--timestamp",
                    "--options",
                    "runtime",
                    "--entitlements",
                ])
                .arg(root().join("apps/doze-app/bundle/entitlements.plist"))
                .args(["--sign", &id])
                .args(ident(t, app))
                .arg(t))?;
        }
        println!("app-bundle: signed with {id}");
    }
    sh(Command::new("codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(app))
}

/// The nested `doze` gets a stable identifier (`dev.doze.cli`) rather than the one codesign derives from its hash;
/// the bundle keeps its Info.plist identifier.
fn ident<'a>(target: &Path, app: &Path) -> &'a [&'a str] {
    if target == app {
        &[]
    } else {
        &["--identifier", "dev.doze.cli"]
    }
}

#[cfg(test)]
mod tests {
    use super::{info_plist, numbers, parse, replaceable};

    #[test]
    fn a_beta_has_numbers_where_apple_wants_them_and_its_version_where_finder_shows_it() {
        for (version, plain) in [
            ("0.4.0", Some("0.4.0")),
            ("0.4.0-beta.12", Some("0.4.0")),
            ("0.4.0-beta", None),
            ("0.4.0-rc.1", None),
            ("0.4.0-beta.1.2", None),
            ("v0.4.0", None),
            ("1.2.3.4", None),
        ] {
            assert_eq!(numbers(version), plain, "{version}");
            let args = ["--version".to_owned(), version.to_owned()];
            assert_eq!(parse(&args).is_ok(), plain.is_some(), "{version}");
        }
        let args = ["--version".to_owned(), "0.4.0-beta.12".to_owned()];
        let o = parse(&args).unwrap_or_else(|e| unreachable!("{e}"));
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
        let p = info_plist(&o, root).unwrap_or_default();
        let after = |key: &str| {
            let (_, rest) = p
                .split_once(&format!("<key>{key}</key>"))
                .unwrap_or_default();
            let (_, rest) = rest.split_once("<string>").unwrap_or_default();
            rest.split_once("</string>")
                .unwrap_or_default()
                .0
                .to_owned()
        };
        assert_eq!(after("CFBundleShortVersionString"), "0.4.0");
        assert_eq!(after("CFBundleVersion"), "0.4.0");
        assert_eq!(after("CFBundleGetInfoString"), "Doze 0.4.0-beta.12");
    }

    #[test]
    fn an_app_this_task_did_not_make_is_never_replaced() {
        let root = std::env::temp_dir().join(format!("xtask-bundle-{}", std::process::id()));
        let go = root.join("Doze.app/Contents/MacOS");
        std::fs::create_dir_all(&go).ok();
        std::fs::write(go.join("doze"), "").ok();
        assert!(
            replaceable(&root.join("Doze.app")).is_err(),
            "the Go app's bundle"
        );
        std::fs::write(go.join("doze-app"), "").ok();
        assert!(replaceable(&root.join("Doze.app")).is_ok(), "one of ours");
        assert!(replaceable(&root.join("None.app")).is_ok(), "nothing there");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_test_bundle_takes_its_own_name_and_no_scheme() {
        let args: Vec<String> = [
            "--id",
            "dev.doze.app.test",
            "--name",
            "Doze Test",
            "--no-scheme",
            "--version",
            "1.2.3",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let o = parse(&args).unwrap_or_else(|e| unreachable!("{e}"));
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
        let p = info_plist(&o, root).unwrap_or_default();
        assert!(p.contains("<string>dev.doze.app.test</string>"));
        assert!(p.contains("<string>Doze Test</string>"));
        assert!(p.contains("<string>1.2.3</string>"));
        assert!(!p.contains("CFBundleURLSchemes"));
        assert!(!p.contains("__"));
        assert!(p.contains("<key>LSUIElement</key>\n  <true/>"));
    }

    #[test]
    fn the_cli_to_put_beside_the_app_is_taken_from_cli() {
        let args: Vec<String> = ["--cli", "/tmp/doze"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let o = parse(&args).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(o.cli.as_deref(), Some(std::path::Path::new("/tmp/doze")));
        let none = parse(&[]).unwrap_or_else(|e| unreachable!("{e}"));
        assert!(none.cli.is_none());
    }
}
