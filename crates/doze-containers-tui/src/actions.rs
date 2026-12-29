//! What a person does from the table of containers: stop one, remove a stopped one
//! after its question, clear every exited one after one question naming them, put the engine to sleep, read the engine's own log, open the sheet of keys. State and keys
//! only: the words are the view crate's.

use crate::logs::{ENGINE, Logs};
use crate::model::{Link, Model};
use crate::msg::{Address, Cmd, Key};
use crate::screens::Ask;
use doze_containers_client::control::{ContainerPhase, VmPhase};
use doze_containers_view::Container;
use doze_containers_view::Here;
use doze_containers_view::left_volumes;
use doze_containers_view::stack::{StackVerb, route};
use doze_containers_view::top::actions;

/// The containers that hold something now, by name: what putting the engine to sleep would stop.
fn awake(m: &Model) -> Vec<String> {
    m.containers
        .iter()
        .filter(|c| {
            matches!(
                c.phase,
                ContainerPhase::Running | ContainerPhase::Dozing | ContainerPhase::Waking
            )
        })
        .map(|c| c.name.clone())
        .collect()
}

/// A container's address as the table shows it; `None`: it has neither a name nor a published port.
pub(crate) fn address(c: &Container, here: Here) -> Option<Address> {
    let at = doze_containers_view::address::of(c, here)?;
    Some(Address {
        container: c.name.clone(),
        connect: doze_containers_view::address::connect(c, &at),
        at,
    })
}

/// `X`: asks before clearing the exited containers that are on screen.
fn clear(m: &mut Model) {
    let shown = m.shown();
    let ids: Vec<String> = m
        .containers
        .iter()
        .filter(|c| c.phase == ContainerPhase::Exited && shown.contains(&c.id))
        .map(|c| c.id.clone())
        .collect();
    if !ids.is_empty() {
        m.ask = Some(Ask::ClearExited { ids });
    }
}

/// `x`: stops the selected container.
/// A shell in `c`, or why there is none.
pub(crate) fn shell(m: &mut Model, c: &doze_containers_view::Container, cmds: &mut Vec<Cmd>) {
    if doze_containers_view::top::shell_key(c, m.vm()).is_some() {
        cmds.push(Cmd::Shell(c.id.clone()));
    } else {
        let why = doze_containers_view::verbs::not_running(c, &m.inv);
        m.refused = why.map(|p| (p.message, m.now_ms));
    }
}

/// The engine had nothing to stop in container `id`. One that is over is as was asked, unless it is about to be
/// started again all the same.
pub(crate) fn nothing_to_stop(m: &mut Model, id: &str) {
    let mut looping = m
        .containers
        .iter()
        .filter(|c| doze_containers_view::restarting::is(c));
    if let Some(c) = looping.find(|c| c.id == id) {
        m.refused = Some((actions::ends_too_soon(c, &m.inv), m.now_ms));
    }
}

fn stop(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let Some(c) = m.selected().filter(|c| actions::can_end(c)) else {
        return;
    };
    let (id, stacked) = (c.id.clone(), route(c, StackVerb::Off));
    if !m.stopping.contains(&id) {
        m.stopping.push(id.clone());
        cmds.push(match stacked {
            Some(ask) => Cmd::TurnOff { id, ask },
            None => Cmd::Stop(id),
        });
    }
}

/// `R`: stops the selected container and starts it again. A stopped one has ⏎ instead.
fn restart(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let Some(c) = m.selected().filter(|c| actions::can_stop(c)) else {
        return;
    };
    let stack = route(c, StackVerb::Off).zip(route(c, StackVerb::On));
    let (id, said) = (c.id.clone(), format!("restarting {}", c.name));
    if !m.stopping.contains(&id) {
        m.stopping.push(id.clone());
        m.said = Some((said, m.now_ms));
        cmds.push(Cmd::Restart { id, stack });
    }
}

/// `z`: puts the selected container to sleep now, as its rule would once it was idle: its next connection
/// wakes it. One that nothing could wake again is refused with why.
fn sleep(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let Some(c) = m.selected() else { return };
    if !matches!(c.phase, ContainerPhase::Running | ContainerPhase::Dozing) {
        return;
    }
    if let Some(why) = doze_containers_view::page::sleep_refused(c, m.here) {
        let why = format!("{} {why}", c.name);
        m.said = None;
        m.refused = Some((why, m.now_ms));
        return;
    }
    let said = format!("{} sleeps: a connection wakes it", c.name);
    let cmd = match route(c, StackVerb::Sleep) {
        Some(ask) => Cmd::TurnOn { ask },
        None => Cmd::Sleep(c.id.clone()),
    };
    m.refused = None;
    m.said = Some((said, m.now_ms));
    cmds.push(cmd);
}

fn remove(m: &mut Model) {
    let Some(c) = m.selected() else { return };
    if actions::can_stop(c) {
        m.refused = Some((actions::stop_first(c), m.now_ms));
        return;
    }
    m.ask = Some(Ask::Container { id: c.id.clone() });
}

/// A key of the table of containers that acts on a container or the engine. Whether it was one.
pub(crate) fn on_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) -> bool {
    let answering = m.link == Link::Up;
    match key {
        Key::Char('x') if answering => stop(m, cmds),
        Key::Char('X') if answering => clear(m),
        Key::Char('R') if answering => restart(m, cmds),
        Key::Char('z') if answering => sleep(m, cmds),
        Key::Backspace if answering => remove(m),
        // Sleeping the engine stops what is awake: asked first, while anything is.
        Key::Char('Z') if m.vm() == Some(VmPhase::Awake) => {
            if awake(m).is_empty() {
                cmds.push(Cmd::SleepEngine { force: false });
            } else {
                m.ask = Some(Ask::SleepEngine);
            }
        }
        // The engine's own log is a file: it reads with the engine asleep, failed or gone.
        Key::Char('L') => {
            m.logs = Some(Logs::new(ENGINE));
            cmds.push(Cmd::EngineLog);
        }
        // Copying wakes nothing: a sleeper's address is the same.
        Key::Char('c') => {
            if let Some(a) = m.selected().and_then(|c| address(c, m.here)) {
                cmds.push(Cmd::Copy(a));
            }
        }
        // The whole command, to paste into a terminal.
        Key::Char('C') => {
            if let Some(mut a) = m.selected().and_then(|c| address(c, m.here))
                && let Some(connect) = a.connect.clone()
            {
                a.at.copy = connect;
                cmds.push(Cmd::Copy(a));
            }
        }
        Key::Char('?') => m.sheet = Some(0),
        _ => return false,
    }
    true
}

/// A key while a question about a container or the engine stands.
pub(crate) fn on_ask(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    let Some(ask) = m.ask.take() else { return };
    match (ask, key) {
        (Ask::Container { id }, Key::Char('y' | 'Y')) => {
            let c = m.containers.iter().find(|c| c.id == id);
            m.leaves = c.and_then(|c| {
                let left = left_volumes::of(c, &m.volumes);
                let said = left_volumes::stays(&c.name, &left, &m.inv)?;
                Some((id.clone(), said.plain()))
            });
            cmds.push(Cmd::Remove { id, volumes: false });
        }
        (Ask::Container { id }, Key::Char('v' | 'V')) => {
            // `v` is a key only when the question offered it: the container has an unnamed volume of its own.
            let has = m
                .containers
                .iter()
                .find(|c| c.id == id)
                .is_some_and(|c| actions::own_volumes(c, &m.volumes).0 > 0);
            if has {
                cmds.push(Cmd::Remove { id, volumes: true });
            }
        }
        // It is done to the container the question named, wherever the selection has gone since.
        (Ask::Sure { id, key, .. }, Key::Char('y' | 'Y')) => {
            m.selected = Some(id);
            on_key(m, key, cmds);
        }
        (Ask::ClearExited { ids }, Key::Char('y' | 'Y')) => {
            cmds.extend(ids.into_iter().map(|id| Cmd::Remove { id, volumes: false }));
        }
        (Ask::SleepEngine, Key::Char('y' | 'Y')) => cmds.push(Cmd::SleepEngine { force: true }),
        (Ask::StopAll { kind }, Key::Char('y' | 'Y')) => crate::stack::stop_all(m, &kind, cmds),
        // Any other key takes the question back.
        _ => {}
    }
}

/// The question that stands about a container or the engine, as the last row says it.
pub(crate) fn question(
    m: &Model,
) -> Option<(doze_containers_view::Line, doze_containers_view::Line)> {
    match m.ask.as_ref()? {
        Ask::Container { id } => {
            let c = m.containers.iter().find(|c| c.id == *id)?;
            Some(actions::remove_question(c, &m.volumes))
        }
        Ask::Sure { title, .. } => Some(doze_containers_view::top::search::sure(title)),
        Ask::ClearExited { ids } => {
            let names: Vec<String> = ids
                .iter()
                .filter_map(|id| m.containers.iter().find(|c| c.id == *id))
                .map(|c| c.name.clone())
                .collect();
            Some(actions::clear_question(&names))
        }
        Ask::SleepEngine => Some(actions::sleep_question(&awake(m))),
        Ask::StopAll { kind } => {
            let names = crate::stack::would_stop(m, kind);
            Some(doze_containers_view::top::stack::stop_question(
                kind, &names,
            ))
        }
        _ => None,
    }
}
