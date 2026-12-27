//! `crate::leaving` on a machine that has an engine: each fact and step is that of the command that owns it
//! (`default`, `env`, `mac`, `uninstall`).

use super::install_plan::{self as plan, DATA};
use super::{Run, default, docker, env, install, mac, uninstall, users, volumes_of};
use crate::leaving::{Engine, Here, Socket};
use crate::place;
use doze_containers_view::Problem;
use doze_containers_view::activation::started_by_hand;
use doze_containers_view::docker::{ContextState, DEFAULT_SOCKET};
use std::path::Path;

pub(crate) fn look(x: &Run<'_, '_>, delete_data: Option<&[String]>) -> Here {
    let place = place::of(x.io);
    let config = docker::config_dir(x);
    let state = docker::context_state(config.as_deref(), &place.docker_host());
    let of_doze = |want: ContextState| {
        let config = config.as_deref().filter(|_| state == want)?;
        Some(env::context_folder(&docker::context_meta(config)))
    };
    let (context, context_old) = (of_doze(ContextState::Present), of_doze(ContextState::Stale));
    let named = context.is_some() || context_old.is_some();
    let in_use = docker::uses_doze(x, config.as_deref());
    let (engine, data, foreign) = if cfg!(target_os = "macos") {
        let engine = on_mac(x);
        // One that sleeps is not woken to be asked: its record is the person's to read.
        let asks = engine.as_ref().is_some_and(|e| e.asked);
        let all = delete_data.and_then(|own| Some((volumes_of::all(x, asks, &place.data)?, own)));
        let foreign = all.map(|(all, own)| all.foreign(own));
        (engine, place.data.clone(), foreign)
    } else {
        let (engine, foreign) = on_linux(x, delete_data).unzip();
        (engine, x.io.host.system_file(DATA), foreign.flatten())
    };
    let (socket, socket_doubt) = socket(x, &place.docker_socket());
    Here {
        socket,
        socket_doubt,
        context_in_use: named && in_use,
        context_in_shell: named && docker::shell_uses_doze(x),
        context_untold: docker::unread(config.as_deref()).filter(|_| named && !in_use),
        context,
        context_old,
        engine,
        foreign,
        data: data.is_dir().then_some(data),
    }
}

/// The default socket when it is doze's to give back, or where it leads when that is in doubt.
fn socket(x: &Run<'_, '_>, engine: &Path) -> (Option<Socket>, Option<(String, String)>) {
    let Some(record) = default::taken(&x.io.home) else {
        return (None, None);
    };
    let at = x.io.host.system_file(DEFAULT_SOCKET);
    let path = at.display().to_string();
    if !record.ours(&at, engine) {
        let to = std::fs::read_link(&at).ok();
        let doubt = to.filter(|to| to == Path::new(&record.ours));
        return (None, doubt.map(|to| (path, to.display().to_string())));
    }
    let script = default::undo_script(&path, record.was.as_deref(), &engine.display().to_string());
    let was = record.was;
    (Some(Socket { path, was, script }), None)
}

/// Asks the engine what runs in it, only while its daemon runs: a connection to the socket would start one.
fn asked(x: &Run<'_, '_>) -> Option<(Vec<String>, Option<u64>)> {
    let runs = doze_containers_client::daemon_runs(&place::of(x.io).socket());
    runs.then(|| {
        let (awake, kept) = uninstall::engine_now(x);
        (awake, kept.bytes)
    })
}

/// The engine, and the volumes in it that no project made ([`Here::foreign`]).
fn on_linux(
    x: &Run<'_, '_>,
    delete_data: Option<&[String]>,
) -> Option<(Engine, Option<Vec<String>>)> {
    let now = install::present(x);
    let left = delete_data.is_some() && x.io.host.system_file(DATA).is_dir();
    let unsure = now.untold.is_some() && x.io.host.system_file(DATA).is_dir();
    if now.none() && !left && !unsure {
        return None;
    }
    let said = if now.none() { None } else { asked(x) };
    let asked = said.is_some();
    let (awake, bytes) = said.unwrap_or_default();
    let me = install::person(x);
    let dzc = own_dzc(x);
    let users = users::look(x, me.as_deref());
    let still_yours = dzc.is_some() || !users.homes.is_empty();
    let alone = !users.any() && !still_yours;
    let volumes = delete_data.filter(|_| alone);
    let data = x.io.host.system_file(DATA);
    let all = volumes.and_then(|own| Some((volumes_of::all(x, !now.none(), &data)?, own)));
    let (volumes_of, foreign) = all
        .map(|(all, own)| (all.others(own), all.foreign(own)))
        .unzip();
    let volumes_of = volumes_of.unwrap_or_default();
    let script = if alone {
        let own = volumes.filter(|_| volumes_of.is_empty());
        let data = data.display().to_string();
        let guard = own.map(|own| volumes_of::guard(&data, own));
        let joined = users::guard(me.as_deref());
        Some(joined + &guard.unwrap_or_default() + &uninstall::script(x, &now, own.is_some()))
    } else {
        // Their own `dzc`, and another home of theirs, reach the engine as a member of the group. One whose own first group
        // it is cannot leave it.
        me.filter(|_| !still_yours && users.listed)
            .map(|me| plan::leave_script(&me))
    };
    let mut others: Vec<String> = users
        .others
        .iter()
        .map(|who| format!("the user {who}"))
        .collect();
    others.extend(users.homes_said());
    others.extend(dzc);
    let engine = Engine {
        installed: !now.none() || unsure,
        awake,
        asked,
        bytes,
        script,
        stuck: uninstall::stuck(&now).filter(|_| others.is_empty() && users.untold.is_none()),
        others,
        untold: users.untold,
        still_yours,
        by_list: users.by_list,
        volumes_of,
    };
    Some((engine, foreign))
}

/// A `dzc` of the person's own on this computer, for them; none when that is the program that asks. It uses the engine whoever
/// set that up, and whatever the engine's record says of it.
pub(super) fn own_dzc(x: &Run<'_, '_>) -> Option<String> {
    if x.inv.standalone() {
        return None;
    }
    let path = x.io.var("PATH");
    let local = x.io.var("HOME").map(|h| Path::new(&h).join(".local/bin"));
    let system = |p: &str| x.io.host.system_file(p);
    let bins = doze_names::users::bins(path.as_deref(), local, &x.io.home, &system);
    let at = doze_names::users::standalone_dzc(&bins, &system("/usr"))?;
    Some(format!("dzc ({})", at.display()))
}

fn on_mac(x: &Run<'_, '_>) -> Option<Engine> {
    let here = mac::here(x).ok()?;
    let by_hand = here.by_hand(&place::of(x.io).socket());
    if here.nothing() && by_hand.is_none() {
        return None;
    }
    let said = asked(x);
    let asked = said.is_some();
    let (awake, bytes) = said.unwrap_or_default();
    let others = here.others(x);
    Some(Engine {
        installed: true,
        awake,
        asked,
        bytes,
        stuck: here.behind_a_link().or_else(|| {
            let mut p = started_by_hand(&by_hand?, x.inv);
            p.notes.clear();
            Some(p.fix(x.inv.cmd("engine stop")))
        }),
        still_yours: !others.is_empty(),
        others,
        untold: here.untold(),
        ..Engine::default()
    })
}

pub(crate) fn take_off(x: &Run<'_, '_>) -> Result<(), Problem> {
    let here = mac::here(x)?;
    if here.nothing() {
        return Ok(());
    }
    crate::copies::done(&x.io.home)?;
    here.take_off(x).map(|_| ())
}
