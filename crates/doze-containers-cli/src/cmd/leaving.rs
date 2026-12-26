//! `crate::leaving` on a machine that has an engine: each fact and step is that of the command that owns it
//! (`default`, `env`, `mac`, `uninstall`).

use super::install_plan::DATA;
use super::{Run, default, docker, env, install, mac, uninstall};
use crate::leaving::{Engine, Here, Socket};
use crate::place;
use doze_containers_view::Problem;
use doze_containers_view::docker::{CONTEXT, ContextState, DEFAULT_SOCKET};

pub(crate) fn look(x: &Run<'_, '_>, delete_data: bool) -> Here {
    let place = place::of(x.io);
    let config = docker::config_dir(x);
    let state = docker::context_state(config.as_deref(), &place.docker_host());
    let context = config
        .as_deref()
        .filter(|_| state == ContextState::Present)
        .map(|c| env::context_folder(&docker::context_meta(c)));
    let (engine, data) = if cfg!(target_os = "macos") {
        (on_mac(x), place.data.clone())
    } else {
        (on_linux(x, delete_data), x.io.host.system_file(DATA))
    };
    Here {
        socket: socket(x),
        context_in_use: context.is_some()
            && docker::current_context(x, config.as_deref()).as_deref() == Some(CONTEXT),
        context,
        engine,
        data: data.is_dir().then_some(data),
    }
}

fn socket(x: &Run<'_, '_>) -> Option<Socket> {
    let record = default::taken(&x.io.home)?;
    let (_, ours) = record.now(&x.io.host.system_file(DEFAULT_SOCKET));
    ours.then(|| Socket {
        script: default::undo_script(&record),
        path: record.socket,
        was: record.was,
    })
}

fn on_linux(x: &Run<'_, '_>, delete_data: bool) -> Option<Engine> {
    let now = install::present(x);
    let left = delete_data && x.io.host.system_file(DATA).is_dir();
    if now.none() && !left {
        return None;
    }
    let (awake, kept) = if now.none() {
        Default::default()
    } else {
        uninstall::engine_now(x)
    };
    Some(Engine {
        installed: !now.none(),
        awake,
        bytes: kept.bytes,
        script: Some(uninstall::script(x, &now, delete_data)),
        stuck: uninstall::stuck(&now),
        others: Vec::new(),
    })
}

fn on_mac(x: &Run<'_, '_>) -> Option<Engine> {
    let here = mac::here(x).ok()?;
    if here.nothing() {
        return None;
    }
    let (awake, kept) = if here.loaded() {
        uninstall::engine_now(x)
    } else {
        Default::default()
    };
    Some(Engine {
        installed: true,
        awake,
        bytes: kept.bytes,
        others: here.others(x),
        ..Engine::default()
    })
}

pub(crate) fn take_off(x: &Run<'_, '_>) -> Result<(), Problem> {
    let here = mac::here(x)?;
    if here.nothing() {
        return Ok(());
    }
    here.take_off(x)
}
