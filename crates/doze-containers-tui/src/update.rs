//! The one place the model changes: a message in, the next model and what it asks for out. Pure.

use crate::history;
use crate::logs;
use crate::model::{Filter, Link, Model, Woke};
use crate::msg::{Cmd, Key, Msg};
use crate::palette;
use crate::screens::{self, Screen};
use doze_containers_client::control::{
    ContainerPhase, ContainerView, EngineView, Event, EventKind, VmPhase,
};
use doze_containers_view::stack::{StackVerb, route};
use doze_containers_view::top::details::Pane;
use doze_containers_view::top::{self, Column};
use doze_containers_view::wake;

/// How long a refusal stays on screen, in milliseconds.
const REFUSAL_SHOWN_MS: u64 = 5000;

/// The next model after `msg` at `now_ms`, and what it asks the edge to do.
#[must_use]
pub fn update(mut m: Model, msg: Msg, now_ms: u64) -> (Model, Vec<Cmd>) {
    m.now_ms = now_ms;
    let mut cmds = Vec::new();
    match msg {
        Msg::Key(key) => on_key(&mut m, key, &mut cmds),
        Msg::Resize => {}
        Msg::Tick => on_tick(&mut m, &mut cmds),
        Msg::Snapshot(s) => {
            m.link = Link::Up;
            m.stats.clear();
            m.known.load(*s, now_ms);
            settled(&mut m, false);
            keep_shelf_row(&mut m);
        }
        Msg::Resumed => m.link = Link::Up,
        Msg::Status(engine) => set_engine(&mut m, engine),
        Msg::Event(event) => on_event(&mut m, event, &mut cmds),
        Msg::Stats(sample) => {
            m.known.measured(&sample);
            history::sampled(&mut m, &sample.containers);
            m.stats = sample.containers;
        }
        Msg::LogLines { id, lines } => {
            if let Some(logs) = m.logs.as_mut().filter(|l| l.id == id) {
                logs.add(lines);
            }
        }
        Msg::WhyLines { id, lines } => m.why = Some((id, lines)),
        Msg::LogEnded { id } => {
            if let Some(logs) = m.logs.as_mut().filter(|l| l.id == id) {
                logs.open = false;
            }
        }
        Msg::Said(what) => match &mut m.logs {
            Some(logs) => logs.said = Some(what),
            None => {
                m.refused = None;
                m.said = Some((what, now_ms));
            }
        },
        Msg::StopAnswered { id } => m.stopping.retain(|s| *s != id),
        Msg::Cleaned(went) => m.shelf.cleaned = Some((went, m.cleaning_from.take())),
        Msg::Refused(why) => {
            // What was refused may have been a stop: no row goes on saying that it stops.
            m.stopping.clear();
            m.said = None;
            m.refused = Some((why, now_ms));
            drop_the_headers_own(&mut m);
        }
        Msg::Lost(why) => {
            m.stopping.clear();
            m.link = Link::Down(why);
            m.stats.clear();
        }
    }
    keep_selection(&mut m);
    history::noted(&mut m);
    logs::beside(&mut m, &mut cmds);
    (m, cmds)
}

/// The selected row of the table on screen stays in it as rows go.
fn keep_shelf_row(m: &mut Model) {
    let last = match m.screen {
        Screen::Images => m.image_lines().len(),
        Screen::Volumes => m.volume_lines().len(),
        _ => 0,
    };
    m.shelf.row = m.shelf.row.min(last.saturating_sub(1));
}

/// The engine's view from an `engine.status` answer (asked while it wakes, for the step): an answer older than
/// what an event already said never takes the step back.
fn set_engine(m: &mut Model, mut v: EngineView) {
    if v.vm == VmPhase::Waking && m.steps_by_event {
        v.step = m.engine.as_ref().and_then(|e| e.step.clone()).or(v.step);
    }
    m.known.set_engine(v, m.now_ms);
    settled(m, false);
}

/// What this screen keeps of the engine's view once the model has it. `by_event` says the stream brought it: a
/// step told by an event means the stream tells the steps, and nothing needs asking for the rest of this wake.
fn settled(m: &mut Model, by_event: bool) {
    match m.engine.as_ref() {
        Some(e) if e.vm == VmPhase::Waking => {
            if by_event && e.step.as_deref().is_some_and(|s| s != "boot") {
                m.steps_by_event = true;
            }
        }
        _ => m.steps_by_event = false,
    }
    drop_the_headers_own(m);
}

/// A wake that failed is said by the header (the engine's own problem): the same sentence, as the refusal of the
/// key that asked for the wake, is not said a second time under it.
fn drop_the_headers_own(m: &mut Model) {
    let problem = m
        .engine
        .as_ref()
        .filter(|e| e.vm == VmPhase::Failed)
        .and_then(|e| e.problem.as_ref());
    let same = matches!((problem, &m.refused), (Some(p), Some((why, _))) if p.message == *why);
    if same {
        m.refused = None;
    }
}

fn on_tick(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let now = m.now_ms;
    if m.woke
        .as_ref()
        .is_some_and(|w| now.saturating_sub(w.wake.at_ms) >= top::WOKE_SHOWN_MS)
    {
        m.woke = None;
    }
    if m.said
        .as_ref()
        .is_some_and(|(_, at)| now.saturating_sub(*at) >= REFUSAL_SHOWN_MS)
    {
        m.said = None;
    }
    // A finished pull's line goes by itself (`Model::pulling`); its layers, if open, close with it.
    if m.pulling().is_none() {
        m.pull_open = false;
    }
    if m.refused
        .as_ref()
        .is_some_and(|(_, at)| now.saturating_sub(*at) >= REFUSAL_SHOWN_MS)
    {
        m.refused = None;
    }
    // While the engine wakes, and only then, its step is read with `engine.status` (which wakes nothing): the
    // stream says `boot` and not the steps after it. Once an event has told a later step, the stream is enough.
    let waking = m.vm() == Some(VmPhase::Waking);
    if waking && !m.steps_by_event && now.saturating_sub(m.asked_ms) >= top::RING_MS {
        m.asked_ms = now;
        cmds.push(Cmd::Status);
    }
}

/// A log that is followed and whose stream ended is read again when its container runs again: the engine ends the
/// stream when a container sleeps. Reading wakes nothing; this only follows a wake that happened.
fn follow_again(m: &mut Model, c: &ContainerView, cmds: &mut Vec<Cmd>) {
    let again = m.logs.as_ref().is_some_and(|l| {
        l.id == c.id && l.following && !l.open && c.phase == ContainerPhase::Running
    });
    if again {
        cmds.push(logs::read(m, &c.id));
        if let Some(l) = &mut m.logs {
            l.lines.clear();
            l.open = true;
            l.up = 0;
        }
    }
}

/// An event: folded by the one fold every surface shares (`doze_containers_view::fold`), then what this screen
/// keeps of it beside the model (a wake's line, the rows that say they stop, a log followed again).
fn on_event(m: &mut Model, event: Event, cmds: &mut Vec<Cmd>) {
    m.known.apply(&event);
    match &event.kind {
        EventKind::Engine(_) => settled(m, true),
        EventKind::Wake { .. } => {
            if let Some((w, container)) = wake::of_event(&event.kind, m.now_ms) {
                // The VM's part of a container's wake is not said: the whole wait follows as soon as it runs.
                if !wake::pending(&w) {
                    m.woke = Some(Woke { wake: w, container });
                }
            }
        }
        EventKind::Stats(sample) => {
            history::sampled(m, &sample.containers);
            m.stats.clone_from(&sample.containers);
        }
        EventKind::Container(c) => {
            if matches!(c.phase, ContainerPhase::Exited | ContainerPhase::Created) {
                m.stopping.retain(|id| *id != c.id);
            }
            follow_again(m, c, cmds);
        }
        EventKind::ContainerRemoved { id } => {
            m.stopping.retain(|s| s != id);
            m.stats.retain(|s| s.id != *id);
        }
        _ => {}
    }
    if m.pulling().is_none() {
        m.pull_open = false;
    }
    keep_shelf_row(m);
}

/// The selection stays on its container while that is shown; otherwise it goes to the first row.
fn keep_selection(m: &mut Model) {
    let shown = m.shown();
    if !m.selected.as_ref().is_some_and(|id| shown.contains(id)) {
        m.selected = shown.into_iter().next();
    }
}

fn step(m: &mut Model, by: isize) {
    let shown = m.shown();
    let at = m
        .selected
        .as_ref()
        .and_then(|id| shown.iter().position(|s| s == id))
        .unwrap_or(0);
    let to = at
        .saturating_add_signed(by)
        .min(shown.len().saturating_sub(1));
    m.selected = shown.get(to).cloned();
}

pub(crate) fn typing(filter: &mut Filter, key: Key) {
    match key {
        Key::Char(c) => filter.text.push(c),
        Key::Backspace => {
            filter.text.pop();
        }
        Key::Enter => filter.typing = false,
        Key::Esc => *filter = Filter::default(),
        _ => {}
    }
}

fn on_enter(m: &Model, cmds: &mut Vec<Cmd>) {
    let (Some(c), Some(_)) = (m.selected(), m.vm()) else {
        return;
    };
    match c.phase {
        // Not into an engine that could not wake: `r` is the key for that, and it is the person's.
        ContainerPhase::Asleep if m.vm() != Some(VmPhase::Failed) => {
            cmds.push(match route(c, StackVerb::On) {
                Some(ask) => Cmd::TurnOn { ask },
                None => Cmd::Start(c.id.clone()),
            });
        }
        ContainerPhase::Running | ContainerPhase::Dozing => {
            cmds.extend(crate::actions::address(c, m.fronted).map(Cmd::Open));
        }
        _ => {}
    }
}

pub(crate) fn on_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    if key == Key::Interrupt {
        m.quit = true;
        return;
    }
    if m.sheet {
        // Any key closes the sheet of keys, and does nothing else.
        m.sheet = false;
        return;
    }
    if m.logs.is_some() {
        logs::on_key(m, key, cmds);
        return;
    }
    if m.ask.is_some() {
        screens::on_ask(m, key, cmds);
        return;
    }
    if m.go_to.is_some() {
        screens::on_go_to(m, key);
        return;
    }
    if m.palette.is_some() {
        palette::on_key(m, key, cmds);
        return;
    }
    if key == Key::Jump {
        // Over the table only: elsewhere the keys are the view's own.
        if m.screen == Screen::Containers {
            m.filter.typing = false;
            m.palette = Some(palette::Palette::default());
        }
        return;
    }
    if m.screen != Screen::Containers {
        screens::on_key(m, key, cmds);
        return;
    }
    if m.filter.typing {
        typing(&mut m.filter, key);
        return;
    }
    if !crate::actions::on_key(m, key, cmds) {
        on_table_key(m, key, cmds);
    }
}

/// A key of the table of containers that moves in it, opens something or wakes.
fn on_table_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    match key {
        Key::Char('q') => m.quit = true,
        Key::Char('/') => m.filter.typing = true,
        Key::Char(':') => m.go_to = Some(String::new()),
        Key::Char('d') => {
            if let Some(id) = m.selected.clone() {
                m.screen = Screen::Details {
                    id,
                    pane: Pane::Facts,
                    down: 0,
                };
                crate::logs::why(m, cmds);
            }
        }
        Key::Char('p') => m.pull_open = m.pulling().is_some() && !m.pull_open,
        Key::Esc => m.filter = Filter::default(),
        Key::Down | Key::Char('j') => step(m, 1),
        Key::Up | Key::Char('k') => step(m, -1),
        Key::Home | Key::Char('g') => step(m, isize::MIN),
        Key::End | Key::Char('G') => step(m, isize::MAX),
        Key::Enter => on_enter(m, cmds),
        // A shell is the person's choice, and the legend says when it wakes: never offered for a stopped one.
        Key::Char('s') if m.link == Link::Up => {
            if let Some(c) = m.selected().filter(|c| top::shell_key(c, m.vm()).is_some()) {
                cmds.push(Cmd::Shell(c.id.clone()));
            }
        }
        Key::Char('l') if m.link == Link::Up => {
            if let Some(id) = m.selected.clone() {
                cmds.push(logs::read(m, &id));
                m.logs = Some(logs::Logs::new(&id));
            }
        }
        // Waking is a person's choice: `w` while it sleeps, `r` after a wake failed. Nothing wakes by itself.
        Key::Char('w') if m.vm() == Some(VmPhase::Asleep) => cmds.push(Cmd::WakeEngine),
        Key::Char('r') if m.vm() == Some(VmPhase::Failed) => cmds.push(Cmd::WakeEngine),
        Key::Char('r') if matches!(m.link, Link::Down(_)) => cmds.push(Cmd::Reconnect(m.next)),
        Key::Char(d) => {
            if let Some(column) = Column::of_key(d) {
                m.sort = m.sort.pressed(column);
            }
        }
        _ => {}
    }
}
