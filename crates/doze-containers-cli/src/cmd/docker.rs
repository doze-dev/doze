//! What Docker's side of this machine looks like, read without changing anything: the `docker` on the PATH (Doze
//! brings none), `DOCKER_HOST` and the current context, the `doze` context, and who holds the default socket. Also
//! the one writer of the `doze` context, which touches nothing but its own directory
//! (`~/.docker/contexts/meta/<sha256 of "doze">/`): never `config.json`, never the current context, never another
//! context.

use super::Run;
use crate::place::{self, Place};
use doze_containers_view::Os;
use doze_containers_view::default::{self, Evidence, Installed};
use doze_containers_view::docker::{
    self, CONTEXT, CONTEXT_DESCRIPTION, ContextState, DEFAULT_SOCKET, DefaultSocket, Docker, Holder,
};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The `docker` program on `PATH`, if there is one.
pub(crate) fn docker_cli(x: &Run<'_, '_>) -> Option<PathBuf> {
    let path = x.io.var("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join("docker"))
        .find(|p| is_program(p))
}

fn is_program(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// How to get a docker CLI on this machine.
pub(crate) fn install_hint_here(x: &Run<'_, '_>) -> String {
    let release = std::fs::read_to_string(x.io.host.system_file("/etc/os-release")).ok();
    docker::install_hint(Os::here(), release.as_deref())
}

/// Docker's configuration directory: `DOCKER_CONFIG`, else `~/.docker`.
pub(crate) fn config_dir(x: &Run<'_, '_>) -> Option<PathBuf> {
    config_dir_of(&|name| x.io.var(name))
}

/// [`config_dir`], from an environment.
pub(crate) fn config_dir_of(var: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    var("DOCKER_CONFIG")
        .map(PathBuf::from)
        .or_else(|| var("HOME").map(|h| Path::new(&h).join(".docker")))
}

/// What a change to where docker points touches: its config file (the current context), its contexts' folder, and
/// the default socket. Files and folders, for a watcher (the app's status line).
pub(crate) fn spots(var: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut out = vec![PathBuf::from(DEFAULT_SOCKET)];
    if let Some(config) = config_dir_of(var) {
        out.push(config.join("config.json"));
        out.push(config.join("contexts").join("meta"));
    }
    out
}

/// Where Docker keeps a context's metadata: `contexts/meta/<sha256 of its name>/meta.json`.
pub(crate) fn context_meta(config: &Path) -> PathBuf {
    let digest = Sha256::digest(CONTEXT.as_bytes());
    config
        .join("contexts")
        .join("meta")
        .join(hex::encode(digest))
        .join("meta.json")
}

/// The `doze` context's metadata as doze writes it, pointing at `host`.
pub(crate) fn context_json(host: &str) -> String {
    let v = serde_json::json!({
        "Name": CONTEXT,
        "Metadata": {"Description": CONTEXT_DESCRIPTION},
        "Endpoints": {"docker": {"Host": host, "SkipTLSVerify": false}},
    });
    serde_json::to_string(&v).unwrap_or_default()
}

/// The `doze` context as it stands, against this engine's `host`.
pub(crate) fn context_state(config: Option<&Path>, host: &str) -> ContextState {
    let Some(config) = config else {
        return ContextState::Absent;
    };
    let Ok(text) = std::fs::read_to_string(context_meta(config)) else {
        return ContextState::Absent;
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(text.as_bytes()) else {
        return ContextState::Foreign;
    };
    if v.pointer("/Metadata/Description").and_then(|d| d.as_str()) != Some(CONTEXT_DESCRIPTION) {
        return ContextState::Foreign;
    }
    if v.pointer("/Endpoints/docker/Host").and_then(|h| h.as_str()) == Some(host) {
        ContextState::Present
    } else {
        ContextState::Stale
    }
}

/// The context docker uses now: `DOCKER_CONTEXT`, else its configuration's `currentContext` (read, never written).
pub(super) fn current_context(x: &Run<'_, '_>, config: Option<&Path>) -> Option<String> {
    x.io.var("DOCKER_CONTEXT").or_else(|| configured(config))
}

/// The one its configuration names, which a shell without a `DOCKER_CONTEXT` uses.
fn configured(config: Option<&Path>) -> Option<String> {
    let text = std::fs::read_to_string(config?.join("config.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(text.as_bytes()).ok()?;
    v.get("currentContext")?.as_str().map(str::to_owned)
}

/// Whether docker uses doze's context, in this shell or in one with nothing set.
pub(super) fn uses_doze(x: &Run<'_, '_>, config: Option<&Path>) -> bool {
    shell_uses_doze(x) || configured(config).as_deref() == Some(CONTEXT)
}

pub(super) fn shell_uses_doze(x: &Run<'_, '_>) -> bool {
    x.io.var("DOCKER_CONTEXT").as_deref() == Some(CONTEXT)
}

/// Docker's configuration file, when it is there and cannot be read: which context it uses cannot be told then.
pub(super) fn unread(config: Option<&Path>) -> Option<PathBuf> {
    let at = config?.join("config.json");
    let unread = match std::fs::read(&at) {
        Ok(text) => serde_json::from_slice::<serde_json::Value>(&text).is_err(),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    };
    unread.then_some(at)
}

/// Who holds the default socket at `path`, from what is there: a link names its owner by where it points; a socket
/// that is not a link is a Docker Engine's on Linux and cannot be told on a Mac.
pub(crate) fn holder(path: &Path, ours: &Path) -> DefaultSocket {
    let shown = path.display().to_string();
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return DefaultSocket {
            path: shown,
            holder: Holder::None,
            target: None,
            live: false,
        };
    };
    let live = std::os::unix::net::UnixStream::connect(path).is_ok();
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(path).unwrap_or_default();
        let t = target.display().to_string();
        let holder = if target == ours {
            Holder::Doze
        } else {
            Holder::by_target(&t)
        };
        return DefaultSocket {
            path: shown,
            holder,
            target: Some(t),
            live,
        };
    }
    use std::os::unix::fs::FileTypeExt;
    let holder = if meta.file_type().is_socket() && cfg!(target_os = "linux") {
        Holder::DockerEngine
    } else {
        Holder::Unknown
    };
    DefaultSocket {
        path: shown,
        holder,
        target: None,
        live,
    }
}

/// Whether `holder`'s runtime is still installed here: each thing its presence would show
/// (`doze_containers_view::default::evidence`) is looked for, a system path through the host (a test's root), a
/// home path under `HOME`, a command on `PATH`. A place that cannot be looked at (no `HOME`, no `PATH`) is said
/// as not known, which counts as installed.
pub(crate) fn installed(x: &Run<'_, '_>, holder: Holder) -> Installed {
    let home = x.io.var("HOME").map(PathBuf::from);
    let path = x.io.var("PATH");
    let found: Vec<Option<bool>> = default::evidence(holder, Os::here())
        .iter()
        .map(|e| match e {
            Evidence::System(p) => Some(exists(&x.io.host.system_file(p))),
            Evidence::Home(p) => home.as_ref().map(|h| exists(&h.join(p))),
            Evidence::Command(c) => path
                .as_ref()
                .map(|dirs| std::env::split_paths(dirs).any(|d| exists(&d.join(c)))),
        })
        .collect();
    default::installed(&found)
}

/// Whether anything is at `p`, a dangling link included (a link left in a bin folder is still a trace).
fn exists(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

/// Everything said about Docker. `ask_version` runs `docker --version` (doctor's row), which nothing else needs.
pub(crate) fn facts(x: &Run<'_, '_>, place: &Place, ask_version: bool) -> Docker {
    let host = place.docker_host();
    let cli = docker_cli(x);
    let config = config_dir(x);
    let cli_version = cli.as_ref().filter(|_| ask_version).and_then(|c| {
        let (code, out) = x.io.host.output(c, &["--version".to_owned()]).ok()?;
        (code == 0).then(|| docker::cli_version(&String::from_utf8_lossy(&out)))?
    });
    Docker {
        context: context_state(config.as_deref(), &host),
        default_socket: holder(
            &x.io.host.system_file(DEFAULT_SOCKET),
            &place.docker_socket(),
        ),
        install_cli: cli.is_none().then(|| install_hint_here(x)),
        cli: cli.map(|p| p.display().to_string()),
        cli_version,
        env_host: x.io.var("DOCKER_HOST"),
        current_context: current_context(x, config.as_deref()),
        host,
    }
}

/// Docker's side as `status` and `doctor` say it, with `docker --version` asked, and what `default` would decide about
/// the default socket as it stands.
pub(crate) fn side(x: &Run<'_, '_>) -> (Docker, default::Decision) {
    let place = place::of(x.io);
    let d = facts(x, &place, true);
    let decision = default::decide(&d.default_socket, installed(x, d.default_socket.holder));
    (d, decision)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_context_lives_under_its_names_hash_and_is_known_by_its_description() {
        let dir = std::env::temp_dir().join(format!("dzc-ctx-{}", std::process::id()));
        let meta = context_meta(&dir);
        let id = meta
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy();
        assert_eq!(id.len(), 64, "a sha256 in hex: {id}");
        assert!(meta.starts_with(dir.join("contexts/meta")));
        assert_eq!(context_state(Some(&dir), "unix:///x"), ContextState::Absent);
        std::fs::create_dir_all(meta.parent().unwrap()).unwrap();
        std::fs::write(&meta, context_json("unix:///x")).unwrap();
        assert_eq!(
            context_state(Some(&dir), "unix:///x"),
            ContextState::Present
        );
        assert_eq!(context_state(Some(&dir), "unix:///y"), ContextState::Stale);
        std::fs::write(&meta, r#"{"Name":"doze","Metadata":{},"Endpoints":{}}"#).unwrap();
        assert_eq!(
            context_state(Some(&dir), "unix:///x"),
            ContextState::Foreign
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
