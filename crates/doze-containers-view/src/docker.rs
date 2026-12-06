//! The Docker pointers: how the person's own `docker` reaches this engine (Doze brings none). An env line, a shell
//! line, a context made only when asked, the machine's default socket; what each says, and what it refuses.
//!
//! The facts ([`Docker`]) are gathered by the caller (which `docker` is on the PATH, what `DOCKER_HOST` is, what is
//! at `/var/run/docker.sock`); the words about them are here.

use crate::invocation::{Invocation, Os};
use crate::text::Line;

/// The machine's default Docker socket.
pub const DEFAULT_SOCKET: &str = "/var/run/docker.sock";
/// The context doze adds.
pub const CONTEXT: &str = "doze";
/// What the context's description says: how a context is known to be doze's own. The same words whichever front
/// door made it, so `dzc context` and `doze containers context` know each other's.
pub const CONTEXT_DESCRIPTION: &str = "Doze Containers (made by doze containers context)";

/// Who serves the machine's default Docker socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    /// Nothing is there.
    None,
    /// This engine.
    Doze,
    /// Docker Desktop.
    DockerDesktop,
    /// OrbStack.
    OrbStack,
    /// Colima.
    Colima,
    /// Rancher Desktop.
    RancherDesktop,
    /// Podman.
    Podman,
    /// Lima.
    Lima,
    /// A Docker Engine (`dockerd`) or a socket unit of the system's.
    DockerEngine,
    /// Something that cannot be told.
    Unknown,
}

impl Holder {
    /// Its name in a sentence.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Holder::None => "nobody",
            Holder::Doze => "Doze",
            Holder::DockerDesktop => "Docker Desktop",
            Holder::OrbStack => "OrbStack",
            Holder::Colima => "Colima",
            Holder::RancherDesktop => "Rancher Desktop",
            Holder::Podman => "Podman",
            Holder::Lima => "Lima",
            Holder::DockerEngine => "Docker Engine",
            Holder::Unknown => "a program doze cannot name",
        }
    }

    /// Its word in a document (`docker-desktop`).
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Holder::None => "none",
            Holder::Doze => "doze",
            Holder::DockerDesktop => "docker-desktop",
            Holder::OrbStack => "orb-stack",
            Holder::Colima => "colima",
            Holder::RancherDesktop => "rancher-desktop",
            Holder::Podman => "podman",
            Holder::Lima => "lima",
            Holder::DockerEngine => "docker-engine",
            Holder::Unknown => "unknown",
        }
    }

    /// The holder a link names by where it points (Docker Desktop `~/.docker/run/docker.sock`, OrbStack
    /// `~/.orbstack/…`, Colima `~/.colima/…`, Rancher Desktop `~/.rd/docker.sock`, Podman, Lima, a Docker Engine).
    #[must_use]
    pub fn by_target(t: &str) -> Holder {
        let has = |s: &str| t.contains(s);
        if has("/.docker/run/") || has("Docker.app") || has("com.docker") {
            Holder::DockerDesktop
        } else if has("/.orbstack/") {
            Holder::OrbStack
        } else if has("/.colima/") {
            Holder::Colima
        } else if has("/.rd/") || has("rancher") {
            Holder::RancherDesktop
        } else if has("podman") {
            Holder::Podman
        } else if has("/.lima/") {
            Holder::Lima
        } else if t == "/run/docker.sock" || t == "/var/run/docker.sock" {
            Holder::DockerEngine
        } else {
            Holder::Unknown
        }
    }
}

/// The default socket as it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultSocket {
    /// Its path.
    pub path: String,
    /// Who holds it.
    pub holder: Holder,
    /// Where it points, when it is a link.
    pub target: Option<String>,
    /// Something answers on it now.
    pub live: bool,
}

/// The `doze` Docker context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextState {
    /// No context named `doze`.
    Absent,
    /// doze's, pointing at this engine.
    Present,
    /// doze's, pointing elsewhere (another Doze home).
    Stale,
    /// A context named `doze` that doze did not make: never touched.
    Foreign,
}

impl ContextState {
    /// Its word in a document.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            ContextState::Absent => "absent",
            ContextState::Present => "present",
            ContextState::Stale => "stale",
            ContextState::Foreign => "foreign",
        }
    }
}

/// How a `docker` typed in this shell reaches this engine, lightest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointed {
    /// `DOCKER_HOST` is this engine's socket.
    Shell,
    /// The current Docker context is doze's, pointing here.
    Context,
    /// The machine's default socket is this engine's.
    DefaultSocket,
    /// It does not.
    No,
}

/// Docker's side of this machine, as the caller found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Docker {
    /// DOCKER_HOST for this engine (`unix:///…/docker.sock`).
    pub host: String,
    /// The `doze` context.
    pub context: ContextState,
    /// The default socket.
    pub default_socket: DefaultSocket,
    /// The `docker` on the PATH, if any.
    pub cli: Option<String>,
    /// Its version as it says it (`29.1`), when it was asked.
    pub cli_version: Option<String>,
    /// How to get a docker CLI on this system, when none is on the PATH.
    pub install_cli: Option<String>,
    /// `DOCKER_HOST` in this shell, when set.
    pub env_host: Option<String>,
    /// The context docker uses now (`DOCKER_CONTEXT`, else its configuration's `currentContext`), when one is set.
    pub current_context: Option<String>,
}

impl Docker {
    /// How this shell's docker reaches the engine.
    #[must_use]
    pub fn pointed(&self) -> Pointed {
        if let Some(h) = &self.env_host {
            return if *h == self.host {
                Pointed::Shell
            } else {
                Pointed::No
            };
        }
        if self.current_context.as_deref() == Some(CONTEXT) && self.context == ContextState::Present
        {
            Pointed::Context
        } else if self.default_socket.holder == Holder::Doze {
            Pointed::DefaultSocket
        } else {
            Pointed::No
        }
    }

    /// `status`'s docker line: `this shell → doze · default socket free`.
    #[must_use]
    pub fn status_line(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        match self.pointed() {
            Pointed::Shell => parts.push("this shell → doze".into()),
            Pointed::Context => parts.push("context \"doze\" → doze".into()),
            Pointed::DefaultSocket => {}
            // With no docker at all there is nothing to point: the line ends saying so.
            Pointed::No if self.cli.is_none() => {}
            Pointed::No => parts.push("not pointed here yet".into()),
        }
        match self.context {
            ContextState::Stale => {
                parts.push("context \"doze\" points at another Doze home".into());
            }
            ContextState::Foreign => {
                parts.push("a context named \"doze\" that doze did not make".into());
            }
            ContextState::Absent | ContextState::Present => {}
        }
        parts.push(match self.default_socket.holder {
            Holder::None => "default socket free".to_owned(),
            Holder::Doze => "default socket → doze".to_owned(),
            h => format!("default socket held by {}", h.name()),
        });
        if self.cli.is_none() {
            parts.push("no docker on PATH".into());
        }
        parts.join(" · ")
    }

    /// The docker line under an empty list: `/opt/homebrew/bin/docker · not pointed here yet`.
    #[must_use]
    pub fn first_line(&self) -> String {
        let Some(cli) = &self.cli else {
            return "none on your PATH (Doze brings none)".to_owned();
        };
        match self.pointed() {
            Pointed::No => format!("{cli} · not pointed here yet"),
            Pointed::Shell => format!("{cli} · this shell → doze"),
            Pointed::Context => format!("{cli} · context \"doze\" → doze"),
            Pointed::DefaultSocket => format!("{cli} · default socket → doze"),
        }
    }

    /// What to do next under an empty list: get a docker, point it here, or run something.
    #[must_use]
    pub fn first_steps(&self, os: Os, inv: &Invocation) -> Vec<Line> {
        if let Some(install) = &self.install_cli {
            return vec![Line::of("Next: ").cool(install.clone())];
        }
        if self.pointed() != Pointed::No {
            return vec![Line::of("Next: ").cool("docker run --rm hello-world")];
        }
        let shell = format!("eval \"$({})\"", inv.cmd("shell-init"));
        let default = inv.cmd("default");
        let width = shell.chars().count().max(default.chars().count()) + 4;
        let pad = |s: &str| format!("{s:<width$}");
        let mut out = vec![Line::of("Next: ").cool(pad(&shell)).dim("this shell")];
        if self.default_socket.holder == Holder::None {
            out.push(Line::of("      ").cool(pad(&default)).dim(format!(
                "every tool on {} (one password)",
                os.this_machine()
            )));
        }
        out
    }
}

/// How to get a docker CLI on this system: Homebrew's `docker` formula (the CLI alone) on a Mac; the distribution's
/// package on Linux, by `/etc/os-release`'s `ID` and `ID_LIKE`.
#[must_use]
pub fn install_hint(os: Os, os_release: Option<&str>) -> String {
    if os == Os::Mac {
        return "brew install docker".into();
    }
    let ids: Vec<&str> = os_release
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.strip_prefix("ID=").or_else(|| l.strip_prefix("ID_LIKE=")))
        .flat_map(|v| v.trim_matches('"').split_whitespace())
        .collect();
    let has = |id: &str| ids.contains(&id);
    if has("debian") || has("ubuntu") {
        "sudo apt install docker-cli".into()
    } else if has("fedora") || has("rhel") || has("centos") {
        "sudo dnf install docker-cli".into()
    } else if has("arch") {
        "sudo pacman -S docker".into()
    } else if has("alpine") {
        "sudo apk add docker-cli".into()
    } else {
        "install your distribution's docker CLI package (often docker-cli)".into()
    }
}

/// What `env` and `shell-init` say beside their lines when docker cannot use them.
#[must_use]
pub fn no_cli_note(install: &str) -> String {
    format!("there is no docker on your PATH (Doze brings none): {install}")
}

/// `docker --version`'s answer as the short version doctor shows: `Docker version 29.1.3, build …` is `29.1`.
#[must_use]
pub fn cli_version(said: &str) -> Option<String> {
    let v = said
        .split_whitespace()
        .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))?
        .trim_end_matches(',');
    let mut parts = v.split('.');
    match (parts.next(), parts.next()) {
        (Some(major), Some(minor)) => Some(format!("{major}.{minor}")),
        (Some(major), None) => Some(major.to_owned()),
        _ => None,
    }
}

/// The shells `shell-init` writes for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// POSIX `sh`.
    Sh,
    /// bash.
    Bash,
    /// zsh.
    Zsh,
    /// fish.
    Fish,
}

impl Shell {
    /// The shell `$SHELL` names (`sh` for anything else).
    #[must_use]
    pub fn of(shell_var: Option<&str>) -> Shell {
        match shell_var.and_then(|s| s.rsplit('/').next()) {
            Some("fish") => Shell::Fish,
            Some("zsh") => Shell::Zsh,
            Some("bash") => Shell::Bash,
            _ => Shell::Sh,
        }
    }
}

/// `env`: `DOCKER_HOST=unix://…` for a .env, or the address alone.
#[must_use]
pub fn env_text(host: &str, host_only: bool) -> String {
    if host_only {
        format!("{host}\n")
    } else {
        format!("DOCKER_HOST={host}\n")
    }
}

/// `shell-init`: the lines to `eval` in a shell's startup file. One answer to "which engine": a `DOCKER_CONTEXT`
/// left set beside `DOCKER_HOST` would be a second one, so it goes.
#[must_use]
pub fn shell_init(shell: Shell, host: &str) -> String {
    let quoted = format!("'{}'", host.replace('\'', r"'\''"));
    match shell {
        Shell::Fish => format!("set -gx DOCKER_HOST {quoted}\nset -e DOCKER_CONTEXT\n"),
        Shell::Sh | Shell::Bash | Shell::Zsh => {
            format!("export DOCKER_HOST={quoted}\nunset DOCKER_CONTEXT\n")
        }
    }
}

#[cfg(test)]
#[path = "docker_tests.rs"]
pub(crate) mod tests;
