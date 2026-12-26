//! `install [--dry-run] [--from FILE]` and `uninstall` (uninstall.rs) on Linux: the engine this program's release
//! carries, through the channel the program came by (its package when a package owns it, else the tarball under
//! /usr/local), checked against the release's `SHA256SUMS`, installed by one privileged script, with the person
//! added to the socket's group.
//!
//! On macOS both verbs are `mac.rs`'s: the engine as a per-user launchd job, run from a copy of the set this
//! program carries.

use super::Run;
use super::install_plan::{self as plan, GROUP, Kind, PACKAGE, PREFIX, Pm, Present, decide};
use super::pin::Pin;
use crate::args::InstallEngine;
use crate::out::{Done, Outcome};
use crate::render::socket::Changed;
use doze_containers_view::context::unwritable;
use doze_containers_view::problem::{Problem, codes};
use doze_containers_view::{Invocation, Line};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The release that is written down of a person's own file, which no later `install` takes for a published one.
const LOCAL: &str = "local";
/// The most `SHA256SUMS` may be.
const SUMS_LIMIT: u64 = 1 << 20;
/// The most an engine's release file may be.
const ARCHIVE_LIMIT: u64 = 512 << 20;

/// Runs `program args`, its standard output when it exits 0.
pub(super) fn ask(x: &Run<'_, '_>, program: &str, args: &[&str]) -> Option<String> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    match x.io.host.output(Path::new(program), &args) {
        Ok((0, out)) => Some(String::from_utf8_lossy(&out).trim().to_owned()),
        _ => None,
    }
}

/// What a package manager says of the engine's package; `None` when it does not have it, or is not on this machine.
///
/// # Errors
/// It is here and could not say.
fn asked(x: &Run<'_, '_>, program: &str, args: &[&str]) -> Result<Option<String>, String> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    match x.io.host.output(Path::new(program), &args) {
        Ok((0, out)) => {
            let said = String::from_utf8_lossy(&out).trim().to_owned();
            Ok(Some(said).filter(|v| !v.is_empty()))
        }
        Ok((1, _)) => Ok(None),
        Ok((code, _)) => Err(format!("`{program}` failed: exit {code}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("`{program}` failed: {e}")),
    }
}

/// The version of the package that dpkg says `said` of: `<status> <version>`. dpkg still knows a package that was removed and
/// not purged, and its version, for the data it left; nothing of the engine runs then.
fn in_place(said: &str) -> Option<String> {
    let (status, version) = said.split_once(' ').unwrap_or(("", said));
    let gone = ["config-files", "not-installed"].contains(&status);
    (!gone).then(|| version.trim().to_owned())
}

/// The engine as it is on this machine: its package, a script install, the socket unit.
pub(super) fn present(x: &Run<'_, '_>) -> Present {
    let query = ["-W", "-f", "${db:Status-Status} ${Version}", PACKAGE];
    let deb = asked(x, "dpkg-query", &query).map(|said| said.and_then(|s| in_place(&s)));
    let rpm = match &deb {
        Ok(Some(_)) => Ok(None),
        _ => asked(x, "rpm", &["-q", "--qf", "%{VERSION}", PACKAGE]),
    };
    let untold = [&deb, &rpm].into_iter().find_map(|a| a.clone().err());
    let deb = deb.ok().flatten().map(|v| (Pm::Deb, v));
    let package = deb.or_else(|| rpm.ok().flatten().map(|v| (Pm::Rpm, v)));
    let lib = x.io.host.system_file(&plan::lib(PREFIX));
    let script = doze_containers_client::launchd::daemon_in(&lib)
        .exists()
        .then(|| {
            std::fs::read_to_string(lib.join("RELEASE"))
                .map(|s| s.trim().to_owned())
                .unwrap_or_default()
        });
    let enabled = ask(x, "systemctl", &["is-enabled", "doze-containers.socket"]).is_some();
    Present {
        untold: untold.filter(|_| package.is_none()),
        package,
        script,
        enabled,
        uninstaller: lib.join("uninstall.sh").exists(),
    }
}

/// The version of the release file `file`, a person's own (`--from`), as the file itself says it.
fn version_in(
    ask: impl Fn(&str, &[&str]) -> Option<String>,
    kind: &Kind,
    file: &Path,
) -> Option<String> {
    let file = file.to_str()?;
    let said = match kind {
        // Its `VERSION` is the commit it was built from.
        Kind::Tarball => ask("tar", &["-xzOf", file, "doze-containers/manifest.json"])
            .and_then(|m| serde_json::from_slice::<serde_json::Value>(m.as_bytes()).ok())
            .and_then(|m| Some(m.get("engine")?.as_str()?.to_owned())),
        Kind::Package(Pm::Deb) => ask("dpkg-deb", &["-f", file, "Version"]),
        Kind::Package(Pm::Rpm) => ask("rpm", &["-qp", "--qf", "%{VERSION}", file]),
    }?;
    let said = plan::upstream(said.trim());
    (!said.is_empty()).then(|| said.to_owned())
}

/// The package manager that owns this program, if one does.
fn owner(x: &Run<'_, '_>) -> Option<Pm> {
    let exe = x.io.host.exe()?;
    let exe = exe.to_str()?;
    if ask(x, "dpkg", &["-S", exe]).is_some() {
        Some(Pm::Deb)
    } else if ask(x, "rpm", &["-qf", exe]).is_some() {
        Some(Pm::Rpm)
    } else {
        None
    }
}

/// The person to add to the group: this user, or the one who ran it under sudo; never root. The variable says who called
/// sudo only for root: in a shell that root opened as somebody else it names root, or another person.
pub(super) fn person(x: &Run<'_, '_>) -> Option<String> {
    let is_person = |u: &String| !u.is_empty() && u != "root";
    ask(x, "id", &["-un"])
        .filter(is_person)
        .or_else(|| x.io.var("SUDO_USER").filter(is_person))
}

pub(super) fn in_group(x: &Run<'_, '_>, user: &str) -> bool {
    ask(x, "id", &["-nG", user]).is_some_and(|g| g.split_whitespace().any(|w| w == GROUP))
}

pub(super) fn not_linux(x: &Run<'_, '_>, verb: &str) -> Problem {
    Problem::new(
        codes::NOT_BUILT,
        format!(
            "`{}` is for macOS and Linux: the engine has no build for this system",
            x.inv.cmd(verb)
        ),
    )
}

pub(super) fn done(said: String, shown: Option<String>, fields: serde_json::Value) -> Done {
    Done::ok(match shown {
        Some(s) => Changed::showing("EngineInstall", said, s, fields),
        None => Changed::ticked("EngineInstall", said, fields),
    })
}

/// The lines of a result that is not one sentence.
pub(super) fn done_lines(said: Vec<Line>, fields: serde_json::Value) -> Done {
    Done::ok(Changed {
        kind: "EngineInstall",
        said,
        shown: None,
        fields,
    })
}

/// The address a release's files are under: `DOZE_RELEASES_URL` (a mirror, or a test's `file://` folder) or the
/// host's.
fn base(x: &Run<'_, '_>, version: &str) -> String {
    x.io.var("DOZE_RELEASES_URL").map_or_else(
        || x.io.host.releases(version),
        |b| b.trim_end_matches('/').to_owned(),
    )
}

fn fetch(x: &Run<'_, '_>, url: &str, limit: u64) -> Result<Vec<u8>, Problem> {
    x.io.host.fetch(url, limit).map_err(|why| {
        Problem::new(
            codes::ENGINE_DOWNLOAD,
            format!("could not download {url}: {why}"),
        )
        .fix(format!(
            "{}   (a file you downloaded yourself)",
            x.inv.cmd("install --from FILE")
        ))
    })
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// A directory only this user can write, for the file root then copies.
fn private_dir() -> Result<PathBuf, Problem> {
    use std::os::unix::fs::DirBuilderExt;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let dir = std::env::temp_dir().join(format!(
        "doze-containers-install-{}-{nanos}",
        std::process::id()
    ));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|e| unwritable(&dir.display().to_string(), &e.to_string()))?;
    Ok(dir)
}

pub(crate) fn install(x: &mut Run<'_, '_>, a: &InstallEngine) -> Outcome {
    if cfg!(target_os = "macos") {
        return super::mac::install(x, a);
    }
    if !cfg!(target_os = "linux") {
        return Err(not_linux(x, "install"));
    }
    let pin = pinned(x);
    let pinned = pin.as_ref().map_or(x.io.version, |p| p.version.as_str());
    let now = present(x);
    let from_name = a
        .from
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned());
    let kind = decide(&now, owner(x), from_name.as_deref(), x.inv)?;
    let user = person(x).filter(|u| !in_group(x, u));
    let current = now.version().is_some_and(|v| plan::upstream(v) == pinned) && now.enabled;
    if current && a.from.is_none() {
        return group_only(x, a, pinned, user);
    }
    // What a file is, it says itself; one that does not is a local build.
    let own = a.from.as_deref().map(|file| {
        version_in(|p, args| ask(x, p, args), &kind, file).unwrap_or_else(|| LOCAL.to_owned())
    });
    let version = own.as_deref().unwrap_or(pinned);
    let (file, sha, shown_from) = match &a.from {
        Some(path) => {
            let bytes = std::fs::read(path).map_err(|e| {
                Problem::new(
                    codes::USAGE,
                    format!("{} cannot be read: {e}", path.display()),
                )
            })?;
            (path.clone(), sha256(&bytes), path.display().to_string())
        }
        None => fetched(x, a, &kind, version, pin.as_ref())?,
    };
    let fields = |did: &str| {
        json!({"version": version, "kind": kind_word(&kind), "from": shown_from, "sha256": sha,
            "addsToGroup": user, "did": did, "dryRun": a.dry_run})
    };
    let release = if a.from.is_some() { LOCAL } else { version };
    let script = plan::install_script(
        &kind,
        &file.display().to_string(),
        &sha,
        release,
        user.as_deref(),
        PREFIX,
    );
    if a.dry_run {
        return Ok(done(
            format!("would fetch {shown_from} (sha256 {sha}), then run as root (one password):"),
            Some(script),
            fields("install"),
        ));
    }
    let ran =
        x.io.host
            .privileged(&format!("install Doze Containers {version}"), &script);
    if a.from.is_none() {
        let _ = file.parent().map(std::fs::remove_dir_all);
    }
    ran?;
    Ok(done(
        installed(version, &kind, user.as_deref(), x.inv),
        None,
        fields("installed"),
    ))
}

/// The engine release this program is pinned to (`Host::engine_pin`: doze's), if any.
fn pinned(x: &Run<'_, '_>) -> Option<Pin> {
    x.io.host.engine_pin().as_deref().and_then(Pin::parse)
}

/// The release's file for this machine, downloaded into a private directory and checked against `SHA256SUMS`.
fn fetched(
    x: &Run<'_, '_>,
    a: &InstallEngine,
    kind: &Kind,
    version: &str,
    pin: Option<&Pin>,
) -> Result<(PathBuf, String, String), Problem> {
    if version == "dev" {
        return Err(Problem::new(
            codes::ENGINE_NO_BUILD,
            "this is a development build: no release carries an engine for it",
        )
        .fix(format!(
            "{}   (an engine release file you built or downloaded)",
            x.inv.cmd("install --from FILE")
        )));
    }
    let machine = std::env::consts::ARCH;
    let Some(name) = plan::asset(kind, version, machine) else {
        return Err(Problem::new(
            codes::ENGINE_NO_BUILD,
            format!(
                "there is no engine build for {machine}: Doze Containers runs on x86_64 and aarch64"
            ),
        ));
    };
    let base = base(x, version);
    let url = format!("{base}/{name}");
    let want = match pin.and_then(|p| p.sha256(&name)) {
        Some(pinned) => pinned,
        None => listed(x, &base, &name)?,
    };
    finish_fetch(x, a, name, url, want)
}

/// The sha256 the release's `SHA256SUMS` lists for `name` (a program with no pinned checksum: `dzc`, or a pin that
/// does not list the file).
fn listed(x: &Run<'_, '_>, base: &str, name: &str) -> Result<String, Problem> {
    let sums = fetch(x, &format!("{base}/{}", plan::SUMS), SUMS_LIMIT)?;
    let sums = String::from_utf8_lossy(&sums);
    plan::checksum_for(&sums, name).ok_or_else(|| {
        Problem::new(
            codes::ENGINE_CHECKSUM,
            format!(
                "{base}/{} does not list {name}: nothing was installed",
                plan::SUMS
            ),
        )
    })
}

/// The file downloaded into a private directory and checked against `want`; on a dry run, only where it would be.
fn finish_fetch(
    x: &Run<'_, '_>,
    a: &InstallEngine,
    name: String,
    url: String,
    want: String,
) -> Result<(PathBuf, String, String), Problem> {
    if a.dry_run {
        // Where the download would be: the script names that file, not the address.
        let would = std::env::temp_dir()
            .join(format!("doze-containers-install-{}", std::process::id()))
            .join(&name);
        return Ok((would, want, url));
    }
    let bytes = fetch(x, &url, ARCHIVE_LIMIT)?;
    let got = sha256(&bytes);
    if got != want {
        return Err(Problem::new(
            codes::ENGINE_CHECKSUM,
            format!(
                "{name} does not match its checksum (expected {want}, got {got}): nothing was installed"
            ),
        ));
    }
    let dir = private_dir()?;
    let path = dir.join(&name);
    if let Err(e) = std::fs::write(&path, &bytes) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(unwritable(&path.display().to_string(), &e.to_string()));
    }
    Ok((path, want, url))
}

/// The engine is already this release: only the group step, if it is needed.
fn group_only(
    x: &mut Run<'_, '_>,
    a: &InstallEngine,
    version: &str,
    user: Option<String>,
) -> Outcome {
    let fields = |did: &str| json!({"version": version, "addsToGroup": user, "did": did, "dryRun": a.dry_run});
    let Some(u) = user.as_deref() else {
        return Ok(done(
            format!("Doze Containers {version} is installed and its socket is on"),
            None,
            fields("none"),
        ));
    };
    let script = plan::group_script(u);
    if a.dry_run {
        return Ok(done(
            format!("Doze Containers {version} is installed; would add {u} to {GROUP} as root:"),
            Some(script),
            fields("group"),
        ));
    }
    x.io.host
        .privileged(&format!("let {u} use Doze Containers"), &script)?;
    Ok(done(
        format!(
            "added {u} to {GROUP}: log out and in, or run `newgrp {GROUP}`, then eval \"$({})\"",
            x.inv.cmd("shell-init")
        ),
        None,
        fields("group"),
    ))
}

fn kind_word(kind: &Kind) -> &'static str {
    match kind {
        Kind::Package(Pm::Deb) => "deb",
        Kind::Package(Pm::Rpm) => "rpm",
        Kind::Tarball => "tarball",
    }
}

fn installed(version: &str, kind: &Kind, user: Option<&str>, inv: &Invocation) -> String {
    let how = match kind {
        Kind::Package(pm) => format!(
            "the {PACKAGE} package ({}: updated and removed with doze)",
            pm.name()
        ),
        Kind::Tarball => format!("in {}", plan::lib(PREFIX)),
    };
    let shell = format!("eval \"$({})\"", inv.cmd("shell-init"));
    let next = match user {
        Some(u) => format!(
            "; {u} is now in {GROUP}: log out and in, or run `newgrp {GROUP}`, then {shell}"
        ),
        None => format!("; it starts on the first docker command: {shell}"),
    };
    format!("installed Doze Containers {version}, {how}{next}")
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
