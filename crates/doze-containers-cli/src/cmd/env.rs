//! `env`, `shell-init` and `context`: ways for the person's own docker to reach this engine, none of them global
//! unless asked. `env` and `shell-init` only print; `context` adds one context named `doze` and never makes it
//! current (`docker context use doze` is the person's step), never touches `config.json` or another context.

use super::{Run, docker};
use crate::args::{DockerContext, ShellKind};
use crate::out::{Done, Outcome};
use crate::place;
use crate::render::socket::{Changed, Env};
use doze_containers_view::context::{self, ContextDid};
use doze_containers_view::docker::{self as words, CONTEXT, ContextState, Shell};

/// What `env` says on stderr when docker cannot use what it prints.
fn note(x: &Run<'_, '_>) -> Option<String> {
    docker::docker_cli(x)
        .is_none()
        .then(|| words::no_cli_note(&docker::install_hint_here(x)))
}

/// `env [--host]`: `DOCKER_HOST=unix://…` for a .env (or the address alone). The socket must be there (an
/// activated engine keeps it even while the daemon is not running).
pub(crate) fn env(x: &mut Run<'_, '_>, host_only: bool) -> Outcome {
    let place = place::of(x.io);
    let socket = place.docker_socket();
    if std::fs::symlink_metadata(&socket).is_err() {
        return Err(place::down(
            x,
            &socket,
            &std::io::Error::from(std::io::ErrorKind::NotFound),
        ));
    }
    let host = place.docker_host();
    Ok(Done::ok(Env {
        text: words::env_text(&host, host_only),
        host,
        note: note(x),
    }))
}

/// `shell-init [--shell]`: the lines to `eval` in a shell's startup file. It never fails and never connects (a
/// shell starts whether or not the engine is installed), and says nothing on stderr, which a shell starting up
/// would show every time.
pub(crate) fn shell_init(x: &mut Run<'_, '_>, shell: Option<ShellKind>) -> Outcome {
    let host = place::of(x.io).docker_host();
    let shell = match shell {
        Some(ShellKind::Fish) => Shell::Fish,
        Some(ShellKind::Zsh) => Shell::Zsh,
        Some(ShellKind::Bash) => Shell::Bash,
        Some(ShellKind::Sh) => Shell::Sh,
        None => Shell::of(x.io.var("SHELL").as_deref()),
    };
    Ok(Done::ok(Env {
        text: words::shell_init(shell, &host),
        host,
        note: None,
    }))
}

/// The `doze` context's own folder: the one its metadata `meta` is in.
pub(super) fn context_folder(meta: &std::path::Path) -> std::path::PathBuf {
    meta.parent().unwrap_or(meta).to_path_buf()
}

/// `context [--remove] [--dry-run]`: the `doze` Docker context, added or removed on the person's word (running
/// this command is the consent). A context of that name that doze did not make is left alone.
pub(crate) fn context(x: &mut Run<'_, '_>, a: &DockerContext) -> Outcome {
    let host = place::of(x.io).docker_host();
    let Some(config) = docker::config_dir(x) else {
        return Err(context::no_docker_config(x.inv));
    };
    let meta = docker::context_meta(&config);
    let file = meta.display().to_string();
    let state = docker::context_state(Some(&config), &host);
    if state == ContextState::Foreign {
        return Err(context::context_foreign(&file, x.inv));
    }
    let dir = &context_folder(&meta);
    let unwritable = |p: &std::path::Path, e: &std::io::Error| {
        context::unwritable(&p.display().to_string(), &e.to_string())
    };
    let json = docker::context_json(&host);
    let did = match (a.remove, state, a.dry_run) {
        (true, ContextState::Absent, _) => ContextDid::NoneToRemove,
        (true, _, true) => ContextDid::WouldRemove {
            dir: dir.display().to_string(),
        },
        (true, _, false) => {
            crate::leaving::drop_context(dir).map_err(|e| unwritable(dir, &e))?;
            ContextDid::Removed
        }
        (false, ContextState::Present, _) => ContextDid::AlreadyHere,
        (false, _, true) => ContextDid::WouldAdd { file: file.clone() },
        (false, _, false) => {
            std::fs::create_dir_all(dir).map_err(|e| unwritable(dir, &e))?;
            std::fs::write(&meta, format!("{json}\n")).map_err(|e| unwritable(&meta, &e))?;
            ContextDid::Added
        }
    };
    let fields = serde_json::json!({"name": CONTEXT, "dockerHost": host, "file": file, "did": did.word(),
        "dryRun": a.dry_run});
    let said = did.said(&host);
    Ok(Done::ok(match did {
        ContextDid::WouldAdd { .. } => Changed::showing("DockerContext", said, json, fields),
        ContextDid::WouldRemove { .. } => Changed {
            kind: "DockerContext",
            said: vec![doze_containers_view::Line::of(said)],
            shown: None,
            fields,
        },
        _ => Changed::ticked("DockerContext", said, fields),
    }))
}
