//! The box that finds any action by what it is called (`^k`): the selected container's first, then every other
//! container's, then the views and the engine. It runs an action through the same keys a person would press, so
//! every question and refusal is the same.

use crate::model::Model;
use crate::msg::{Cmd, Key};
use crate::screens::{self};
use doze_containers_client::control::{ContainerPhase, ContainerView, VmPhase};
use doze_containers_view::stack::{StackVerb, route};
use doze_containers_view::top::shelf_view::View;
use doze_containers_view::top::{self, actions};

/// What has been typed, and the row the keys act on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Palette {
    pub typed: String,
    pub row: usize,
}

/// What a row does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Does {
    /// Selects the container, then presses the key.
    On(String, Key),
    Start(String),
    Sleep(String),
    Go(View),
    Press(Key),
}

/// One row: what it does in words, and what comes of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) title: String,
    pub(crate) detail: String,
    pub(crate) does: Does,
}

fn item(title: impl Into<String>, detail: impl Into<String>, does: Does) -> Item {
    Item {
        title: title.into(),
        detail: detail.into(),
        does,
    }
}

fn of_container(m: &Model, c: &ContainerView, out: &mut Vec<Item>) {
    let (name, id) = (&c.name, c.id.clone());
    let on = |key| Does::On(id.clone(), key);
    let answering = m.vm().is_some();
    match c.phase {
        ContainerPhase::Asleep if m.vm() != Some(VmPhase::Failed) => out.push(item(
            format!("Wake {name}"),
            "a connection would too",
            on(Key::Enter),
        )),
        ContainerPhase::Exited | ContainerPhase::Created if answering => {
            out.push(item(format!("Start {name}"), "", Does::Start(id.clone())))
        }
        ContainerPhase::Running | ContainerPhase::Dozing => {
            if crate::actions::address(c, m.fronted).is_some() {
                out.push(item(
                    format!("Connect to {name}"),
                    "its address",
                    on(Key::Enter),
                ));
            }
            if doze_containers_view::page::can_sleep(c, m.fronted) {
                out.push(item(
                    format!("Sleep {name}"),
                    "a connection wakes it",
                    Does::Sleep(id.clone()),
                ));
            }
        }
        _ => {}
    }
    if actions::can_stop(c) {
        let verb = actions::stop_word(c);
        let title = format!("{}{} {name}", verb[..1].to_uppercase(), &verb[1..]);
        out.push(item(title, "nothing wakes it after", on(Key::Char('x'))));
    }
    out.push(item(
        format!("Logs of {name}"),
        "reading wakes nothing",
        on(Key::Char('l')),
    ));
    if let Some(does) = top::shell_key(c, m.vm()) {
        let wakes = if does.contains("wakes") {
            "wakes it"
        } else {
            ""
        };
        out.push(item(format!("Shell in {name}"), wakes, on(Key::Char('s'))));
    }
    out.push(item(format!("Details of {name}"), "", on(Key::Char('d'))));
    if !actions::can_stop(c) {
        out.push(item(
            format!("Remove {name}"),
            "asks first",
            on(Key::Backspace),
        ));
    }
}

fn everywhere(m: &Model, out: &mut Vec<Item>) {
    out.push(item("Go to images", "", Does::Go(View::Images)));
    out.push(item("Go to volumes", "", Does::Go(View::Volumes)));
    out.push(item(
        "Go to disk",
        "what a clean-up would remove",
        Does::Go(View::Disk),
    ));
    out.push(item("Go to engine", "", Does::Go(View::Engine)));
    match m.vm() {
        Some(VmPhase::Awake) => out.push(item(
            "Sleep the engine",
            "asks while containers run",
            Does::Press(Key::Char('Z')),
        )),
        Some(VmPhase::Asleep) => out.push(item("Wake the engine", "", Does::Press(Key::Char('w')))),
        _ => {}
    }
    out.push(item(
        "Show the engine's log",
        "",
        Does::Press(Key::Char('L')),
    ));
    out.push(item("Show every key", "", Does::Press(Key::Char('?'))));
    out.push(item("Quit", "", Does::Press(Key::Char('q'))));
}

/// The rows that hold every typed word, in order. Before anything is typed: the selected container's and the
/// ones for everywhere.
pub(crate) fn items(m: &Model, typed: &str) -> Vec<Item> {
    let mut all = Vec::new();
    if m.link == crate::model::Link::Up {
        let others = m
            .containers
            .iter()
            .filter(|c| !typed.is_empty() && Some(&c.id) != m.selected.as_ref());
        for c in m.selected().into_iter().chain(others) {
            of_container(m, c, &mut all);
        }
    }
    everywhere(m, &mut all);
    let typed = typed.to_lowercase();
    all.retain(|i| {
        let title = i.title.to_lowercase();
        typed.split_whitespace().all(|w| title.contains(w))
    });
    all
}

/// A key while the box is open.
pub(crate) fn on_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    let Some(mut open) = m.palette.take() else {
        return;
    };
    let found = items(m, &open.typed);
    match key {
        Key::Esc | Key::Jump => return,
        Key::Enter => {
            if let Some(chosen) = found.into_iter().nth(open.row) {
                run(m, chosen.does, cmds);
            }
            return;
        }
        Key::Down => open.row = (open.row + 1).min(found.len().saturating_sub(1)),
        Key::Up => open.row = open.row.saturating_sub(1),
        Key::Char(c) => {
            open.typed.push(c);
            open.row = 0;
        }
        Key::Backspace => {
            open.typed.pop();
            open.row = 0;
        }
        _ => {}
    }
    m.palette = Some(open);
}

fn run(m: &mut Model, does: Does, cmds: &mut Vec<Cmd>) {
    let find = |id: &str| m.containers.iter().find(|c| c.id == id);
    match does {
        Does::Start(id) => {
            let Some(c) = find(&id) else { return };
            cmds.push(match route(c, StackVerb::On) {
                Some(ask) => Cmd::TurnOn { ask },
                None => Cmd::Start(id),
            });
        }
        Does::Sleep(id) => {
            let Some(c) = find(&id) else { return };
            cmds.push(match route(c, StackVerb::Sleep) {
                Some(ask) => Cmd::TurnOn { ask },
                None => Cmd::Sleep(id),
            });
        }
        Does::Go(view) => screens::go(m, view),
        Does::On(id, key) => {
            // A filter that hides it gives way: the key acts on the selected row.
            if !m.shown().contains(&id) {
                m.filter = crate::model::Filter::default();
            }
            m.selected = Some(id);
            crate::update::on_key(m, key, cmds);
        }
        Does::Press(key) => crate::update::on_key(m, key, cmds),
    }
}
