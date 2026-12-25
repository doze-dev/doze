//! The one search (`^k`): it finds any container, image, volume or screen by its name and goes there, and any action
//! by what it is called. Before anything is typed it offers what can be done to the selected container, the safe
//! things first, then the engine's actions and the screens. It runs an action through the same keys a person would
//! press, so every question and refusal is the same.

use crate::model::Model;
use crate::msg::{Cmd, Key};
use crate::screens::{self};
use crate::update::PAGE;
use doze_containers_client::control::{ContainerPhase, VmPhase};
use doze_containers_view::Container;
use doze_containers_view::machine;
use doze_containers_view::stack::{StackVerb, route};
use doze_containers_view::top::details::Pane;
use doze_containers_view::top::search::{Kind, rank};
use doze_containers_view::top::shelf_view::View;
use doze_containers_view::top::{self, actions};
use doze_containers_view::{container, shelf};
use doze_order::Order;

/// What has been typed, and the row the keys act on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Palette {
    pub typed: String,
    pub row: usize,
    /// The highlighted row, by its kind and its words: it stays highlighted when the list changes under it.
    pub(crate) picked: Option<(Kind, String)>,
}

impl Palette {
    /// The box as it opens, on its first action.
    pub(crate) fn open(m: &Model) -> Palette {
        Palette {
            picked: items(m, "").into_iter().next().map(|i| i.key()),
            ..Palette::default()
        }
    }

    /// Where the highlighted row stands among `found`.
    pub(crate) fn at(&self, found: &[Item]) -> usize {
        let picked = self.picked.as_ref();
        picked
            .and_then(|p| found.iter().position(|i| i.key() == *p))
            .unwrap_or_else(|| self.row.min(found.len().saturating_sub(1)))
    }
}

/// What a row does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Does {
    /// Selects the container, then presses the key.
    On(String, Key),
    Start(String),
    Sleep(String),
    /// Opens the container's details on one of their panes.
    Pane(String, Pane),
    Go(View),
    /// Opens the screen of a Compose project or a doze stack.
    Stack(doze_containers_view::container::GroupKind),
    /// Goes to the images, the one of this name selected.
    Image(String),
    /// Goes to the volumes, the one of this whole name selected.
    Volume(String),
    Press(Key),
    /// `engine.warm`.
    Warm(Option<u64>),
}

/// One row: what it is, its name or what it does in words, and what comes of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) kind: Kind,
    pub(crate) title: String,
    pub(crate) detail: String,
    pub(crate) does: Does,
}

impl Item {
    /// What tells it from every other row: two kinds may hold the same name.
    fn key(&self) -> (Kind, String) {
        (self.kind, self.title.clone())
    }
}

fn item(title: impl Into<String>, detail: impl Into<String>, does: Does) -> Item {
    Item {
        kind: Kind::Action,
        title: title.into(),
        detail: detail.into(),
        does,
    }
}

/// A hint with the key that does the same from the list, so the key is learnt where the action is found.
fn keyed(detail: &str, key: &str) -> String {
    if detail.is_empty() {
        key.to_owned()
    } else {
        format!("{detail} · {key}")
    }
}

/// What a person most likely wants of `c` now, which never ends anything: the box opens on the first of these.
fn first_of(m: &Model, c: &Container, out: &mut Vec<Item>) {
    let (name, id) = (&c.name, c.id.clone());
    let on = |key| Does::On(id.clone(), key);
    let answering = m.vm().is_some();
    match c.phase {
        ContainerPhase::Asleep if m.vm() != Some(VmPhase::Failed) => out.push(item(
            format!("Wake {name}"),
            keyed("a connection would too", "⏎"),
            on(Key::Enter),
        )),
        ContainerPhase::Exited | ContainerPhase::Created if answering => {
            out.push(item(format!("Start {name}"), "⏎", Does::Start(id.clone())))
        }
        ContainerPhase::Running | ContainerPhase::Dozing
            if crate::actions::address(c, m.fronted).is_some() =>
        {
            out.push(item(
                format!("Connect to {name}"),
                keyed("its address", "⏎"),
                on(Key::Enter),
            ));
        }
        _ => {}
    }
    out.push(item(
        format!("Logs of {name}"),
        keyed("reading wakes nothing", "l"),
        on(Key::Char('l')),
    ));
    if let Some(does) = top::shell_key(c, m.vm()) {
        let wakes = if does.contains("wakes") {
            "wakes it"
        } else {
            ""
        };
        let shell = format!("Shell in {name}");
        out.push(item(shell, keyed(wakes, "s"), on(Key::Char('s'))));
    }
    out.push(item(format!("Details of {name}"), "d", on(Key::Char('d'))));
    out.push(item(
        format!("Files of {name}"),
        keyed("looking wakes nothing", "d f"),
        Does::Pane(id.clone(), Pane::Files),
    ));
    out.push(item(
        format!("Environment of {name}"),
        keyed("secrets hidden until asked", "d e"),
        Does::Pane(id.clone(), Pane::Env),
    ));
    out.push(item(
        format!("Inspect {name}"),
        keyed("everything, as JSON", "d i"),
        Does::Pane(id.clone(), Pane::Inspect),
    ));
}

fn of_container(m: &Model, c: &Container, out: &mut Vec<Item>) {
    first_of(m, c, out);
    let (name, id) = (&c.name, c.id.clone());
    let on = |key| Does::On(id.clone(), key);
    if let Some(a) = crate::actions::address(c, m.fronted) {
        out.push(item(
            format!("Copy the address of {name}"),
            "c",
            on(Key::Char('c')),
        ));
        if a.connect.is_some() {
            let how = format!("Copy how to connect to {name}");
            out.push(item(how, "C", on(Key::Char('C'))));
        }
    }
    // What ends something comes last: Enter on a box just opened never stops anything.
    let awake = matches!(c.phase, ContainerPhase::Running | ContainerPhase::Dozing);
    if awake && doze_containers_view::page::can_sleep(c, m.fronted) {
        out.push(item(
            format!("Sleep {name}"),
            keyed("a connection wakes it", "z"),
            Does::Sleep(id.clone()),
        ));
    }
    if actions::can_stop(c) {
        let verb = actions::stop_word(c);
        let title = format!("{}{} {name}", verb[..1].to_uppercase(), &verb[1..]);
        let after = keyed("nothing wakes it after", "x");
        out.push(item(title, after, on(Key::Char('x'))));
        out.push(item(format!("Restart {name}"), "R", on(Key::Char('R'))));
    } else {
        out.push(item(
            format!("Remove {name}"),
            keyed("asks first", "⌫"),
            on(Key::Backspace),
        ));
    }
}

/// A thing found by its name.
fn named(kind: Kind, title: impl Into<String>, detail: impl Into<String>, does: Does) -> Item {
    Item {
        kind,
        ..item(title, detail, does)
    }
}

/// The screens, each by its name.
fn screens_of(out: &mut Vec<Item>) {
    for view in View::ALL {
        let name = view.name();
        let title: String = name
            .chars()
            .enumerate()
            .map(|(n, c)| if n == 0 { c.to_ascii_uppercase() } else { c })
            .collect();
        let detail = match view {
            View::Disk => "what a clean-up would remove",
            View::Settings => "memory, CPUs, warm time, proxy, mirrors, addresses",
            _ => "",
        };
        out.push(named(Kind::Screen, title, detail, Does::Go(view)));
    }
}

/// Every container, image and volume the engine keeps, each by its name with how it stands or what it holds.
/// The containers with the live ones first: awake, then asleep, then the rest, each in the engine's order. Among
/// equal matches the one a person can use now is the likelier meaning.
fn live_first(m: &Model) -> Vec<&Container> {
    let mut all: Vec<&Container> = m.containers.iter().collect();
    all.order_by_key(|c| match c.phase {
        ContainerPhase::Running | ContainerPhase::Waking | ContainerPhase::Dozing => 0,
        ContainerPhase::Asleep => 1,
        _ => 2,
    });
    all
}

fn things(m: &Model, out: &mut Vec<Item>) {
    for c in live_first(m) {
        let state = container::state(c);
        let does = Does::Pane(c.id.clone(), Pane::Facts);
        out.push(named(Kind::Container, c.name.clone(), state, does));
    }
    for (kind, members) in container::groups(&m.containers) {
        if let Some(tag) = kind.tag() {
            // `compose · 2 of 3 awake`: what it is, then how it stands.
            let what = tag.rsplit(" · ").next().unwrap_or_default();
            let detail = format!(
                "{what} · {}",
                doze_containers_view::top::stack::summary(&members)
            );
            let title = kind.label().to_owned();
            out.push(named(Kind::Stack, title, detail, Does::Stack(kind)));
        }
    }
    for i in shelf::images(&m.images, &m.containers, &m.arch, m.now_ms) {
        let does = Does::Image(i.name.clone());
        out.push(named(Kind::Image, i.name, i.own, does));
    }
    for v in shelf::volumes(&m.volumes, &m.containers) {
        out.push(named(Kind::Volume, v.name, v.size, Does::Volume(v.full)));
    }
}

/// What is done to the engine and the view itself.
fn everywhere(m: &Model, out: &mut Vec<Item>) {
    match m.vm() {
        Some(VmPhase::Awake) => out.push(item(
            "Sleep the engine",
            "asks while containers run",
            Does::Press(Key::Char('Z')),
        )),
        Some(VmPhase::Asleep) => out.push(item("Wake the engine", "", Does::Press(Key::Char('w')))),
        _ => {}
    }
    for (word, secs) in machine::WARM_CHOICES {
        if m.engine.as_ref().is_some_and(|e| e.warm_secs != secs) {
            let title = format!("Keep the engine warm: {}", word.to_lowercase());
            out.push(item(
                title,
                "after its last container stops",
                Does::Warm(secs),
            ));
        }
    }
    out.push(item(
        "Show the engine's log",
        "",
        Does::Press(Key::Char('L')),
    ));
    out.push(item("Show every key", "", Does::Press(Key::Char('?'))));
    out.push(item("Quit", "", Does::Press(Key::Char('q'))));
}

/// What the box offers. Before anything is typed: what can be done to the selected container, then to the engine,
/// then the screens. Once something is: every container, image, volume and screen whose name holds every typed
/// word, the best match first in its group, then the actions called so, in the order they are offered in.
pub(crate) fn items(m: &Model, typed: &str) -> Vec<Item> {
    let asked = !typed.trim().is_empty();
    let mut actions = Vec::new();
    if m.link == crate::model::Link::Up {
        let others = live_first(m)
            .into_iter()
            .filter(|c| asked && Some(&c.id) != m.selected.as_ref());
        for c in m.selected().into_iter().chain(others) {
            of_container(m, c, &mut actions);
        }
    }
    everywhere(m, &mut actions);
    let mut screens = Vec::new();
    screens_of(&mut screens);
    if !asked {
        actions.extend(screens);
        return actions;
    }
    let mut found = Vec::new();
    things(m, &mut found);
    found.extend(screens);
    let mut ranked: Vec<(Kind, u8, Item)> = found
        .into_iter()
        .filter_map(|i| rank(&i.title, typed).map(|r| (i.kind, r, i)))
        .collect();
    // Stable: equal matches of a kind keep the order the engine lists them in.
    ranked.order_by_key(|(kind, rank, _)| (*kind, *rank));
    let mut all: Vec<Item> = ranked.into_iter().map(|(_, _, i)| i).collect();
    all.extend(
        actions
            .into_iter()
            .filter(|i| rank(&i.title, typed).is_some()),
    );
    all
}

/// A key while the box is open.
pub(crate) fn on_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    let Some(mut open) = m.palette.take() else {
        return;
    };
    let found = items(m, &open.typed);
    let at = open.at(&found);
    let last = found.len().saturating_sub(1);
    let row = match key {
        Key::Esc | Key::Jump => return,
        Key::Enter => {
            // What was highlighted, or nothing if it is no longer offered.
            let gone = open
                .picked
                .as_ref()
                .is_some_and(|p| found.get(at).is_none_or(|i| i.key() != *p));
            if gone {
                open.picked = None;
                m.palette = Some(open);
            } else if let Some(chosen) = found.into_iter().nth(at) {
                run(m, chosen.does, cmds);
            } else {
                // Nothing is found: the box stays for what is typed next.
                m.palette = Some(open);
            }
            return;
        }
        Key::Down => (at + 1).min(last),
        Key::Up => at.saturating_sub(1),
        Key::PageDown => (at + PAGE.unsigned_abs()).min(last),
        Key::PageUp => at.saturating_sub(PAGE.unsigned_abs()),
        Key::Char(c) => {
            open.typed.push(c);
            0
        }
        Key::Backspace => {
            open.typed.pop();
            0
        }
        _ => at,
    };
    let found = items(m, &open.typed);
    open.row = row.min(found.len().saturating_sub(1));
    open.picked = found.into_iter().nth(open.row).map(|i| i.key());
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
            m.selected = Some(id);
            crate::actions::on_key(m, Key::Char('z'), cmds);
        }
        Does::Stack(kind) => {
            home(m, cmds);
            // Leaving its screen comes back to its heading in the list.
            if !m.groups().iter().any(|g| g.kind == kind) {
                m.filter = crate::model::Filter::default();
            }
            m.selected = crate::stack::rows(m, &kind).first().map(|r| r.id.clone());
            m.on_group = Some(kind.clone());
            crate::stack::open(m, kind, cmds);
        }
        Does::Go(view) => {
            home(m, cmds);
            screens::go(m, view);
        }
        Does::Image(name) => {
            home(m, cmds);
            screens::go(m, View::Images);
            // The row follows what it holds (`Shelf::on`), wherever that stands in the table.
            m.shelf.on = Some(name);
        }
        Does::Volume(full) => {
            home(m, cmds);
            screens::go(m, View::Volumes);
            m.shelf.on = Some(full);
        }
        Does::Pane(id, pane) => {
            home(m, cmds);
            // A filter that hides it gives way: leaving its details comes back to its row.
            if !m.shown().contains(&id) {
                m.filter = crate::model::Filter::default();
            }
            m.selected = Some(id.clone());
            m.reveal = false;
            m.back = None;
            if pane == Pane::Files {
                crate::files::open(m, &id, cmds);
            } else {
                m.screen = screens::Screen::Details { id, pane, down: 0 };
            }
            crate::logs::why(m, cmds);
        }
        Does::Warm(secs) => {
            let word = machine::warm_word(secs).to_lowercase();
            m.said = Some((format!("warm time: {word}"), m.now_ms));
            cmds.push(Cmd::KeepWarm(secs));
        }
        Does::On(id, key) => {
            home(m, cmds);
            // A filter that hides it gives way: the key acts on the selected row.
            if !m.shown().contains(&id) {
                m.filter = crate::model::Filter::default();
            }
            m.selected = Some(id);
            crate::update::on_key(m, key, cmds);
        }
        // Leaving is leaving, whatever `q` would do from here.
        Does::Press(Key::Char('q')) => m.quit = true,
        Does::Press(key) => {
            home(m, cmds);
            crate::update::on_key(m, key, cmds);
        }
    }
}

/// Back to the table of containers, where the keys an action stands for are.
fn home(m: &mut Model, cmds: &mut Vec<Cmd>) {
    if m.logs.take().is_some() {
        cmds.push(Cmd::LogsStop);
    }
    m.screen = crate::screens::Screen::Containers;
    // The keys an action stands for act on a container, never on a group's heading.
    m.on_group = None;
}
