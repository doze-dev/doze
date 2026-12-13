//! The one place the model changes: a message in, the next model and what it asks for out. Pure.

use crate::logs;
use crate::model::{Filter, Link, Model, Woke};
use crate::msg::{Cmd, Key, Msg};
use crate::screens::{self, Pulling, Screen};
use doze_containers_client::control::{
    ContainerPhase, ContainerView, EngineView, Event, EventKind, PullProgress, VmPhase,
};
use doze_containers_view::pull::Pull;
use doze_containers_view::top::details::Pane;
use doze_containers_view::top::{self, Column};
use doze_containers_view::{needs, wake};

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
        Msg::Loaded {
            engine,
            containers,
            disk,
        } => {
            m.link = Link::Up;
            m.containers = containers;
            m.disk = disk;
            m.stats.clear();
            set_engine(&mut m, engine, false);
        }
        Msg::Status(engine) => set_engine(&mut m, engine, false),
        Msg::Event(event) => on_event(&mut m, event, &mut cmds),
        Msg::Stats(sample) => m.stats = sample.containers,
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
        shelf @ Msg::Shelf { .. } => on_shelf(&mut m, shelf),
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
            m.waking_since_ms = None;
        }
    }
    keep_selection(&mut m);
    (m, cmds)
}

/// What the engine keeps beside containers, as just read.
fn on_shelf(m: &mut Model, msg: Msg) {
    let Msg::Shelf {
        images,
        volumes,
        disk,
        would,
        would_all,
    } = msg
    else {
        return;
    };
    m.shelf.read = true;
    m.shelf.images = images;
    m.shelf.volumes = volumes;
    m.shelf.would = would;
    m.shelf.would_all = would_all;
    m.disk = disk.or(m.disk);
    let last = match m.screen {
        Screen::Images => m.image_lines().len(),
        Screen::Volumes => m.volume_lines().len(),
        _ => 0,
    };
    m.shelf.row = m.shelf.row.min(last.saturating_sub(1));
}

/// The engine's view as it now is. `by_event` says the stream brought it: a step told by an event means the
/// stream tells the steps, and nothing needs asking for the rest of this wake.
fn set_engine(m: &mut Model, mut v: EngineView, by_event: bool) {
    if v.vm == VmPhase::Waking {
        m.waking_since_ms.get_or_insert(m.now_ms);
        if by_event && v.step.as_deref().is_some_and(|s| s != "boot") {
            m.steps_by_event = true;
        }
        // An answer that is older than what an event already said never takes the step back.
        if !by_event && m.steps_by_event {
            v.step = m.engine.as_ref().and_then(|e| e.step.clone()).or(v.step);
        }
    } else {
        m.waking_since_ms = None;
        m.steps_by_event = false;
    }
    m.engine = Some(v);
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
    if m.pull
        .as_ref()
        .and_then(|p| p.ready_ms)
        .is_some_and(|at| now.saturating_sub(at) >= top::WOKE_SHOWN_MS)
    {
        m.pull = None;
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

fn upsert(containers: &mut Vec<ContainerView>, c: ContainerView) {
    match containers.iter_mut().find(|old| old.id == c.id) {
        Some(old) => *old = c,
        None => containers.push(c),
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

fn on_event(m: &mut Model, event: Event, cmds: &mut Vec<Cmd>) {
    if let Some((w, container)) = wake::of_event(&event.kind, m.now_ms) {
        // The VM's part of a container's wake is not said: the whole wait follows as soon as the container runs.
        if !wake::pending(&w) {
            m.woke = Some(Woke { wake: w, container });
        }
        return;
    }
    match event.kind {
        EventKind::Engine(v) => set_engine(m, v, true),
        EventKind::Container(c) => {
            if matches!(c.phase, ContainerPhase::Exited | ContainerPhase::Created) {
                m.stopping.retain(|id| *id != c.id);
            }
            follow_again(m, &c, cmds);
            upsert(&mut m.containers, *c);
        }
        EventKind::ContainerRemoved { id } => {
            m.containers.retain(|c| c.id != id);
            m.stopping.retain(|s| *s != id);
            m.stats.retain(|s| s.id != id);
        }
        EventKind::Pull(step) => on_pull(m, &step),
        EventKind::NeedsYou(n) => {
            // A pull that failed is no longer on its way: its notice says so where notices are said.
            if needs::Kind::of(&n.kind) == needs::Kind::PullFailed && !n.cleared {
                m.pull = None;
            }
            if let Some(e) = &mut m.engine {
                needs::apply(&mut e.needs_you, n);
            }
        }
        EventKind::Stats(sample) => m.stats = sample.containers,
        // The stock's events are asked for only by a client that follows them (`events_and_stock`).
        EventKind::ExecExited { .. }
        | EventKind::Wake { .. }
        | EventKind::Image(_)
        | EventKind::ImageRemoved { .. }
        | EventKind::Volume(_)
        | EventKind::VolumeRemoved { .. }
        | EventKind::Disk { .. }
        | EventKind::Unknown => {}
    }
}

/// A step of a pull, whoever started it (storyboard tui-11). The engine tells only the client that asked today;
/// when it tells everyone, the line appears here with no other change.
fn on_pull(m: &mut Model, step: &PullProgress) {
    let seen = m.pull.get_or_insert_with(|| Pulling {
        pull: Pull::default(),
        ready_ms: None,
        open: false,
    });
    if matches!(step, PullProgress::Resolved { .. }) {
        seen.ready_ms = None;
    }
    seen.pull.apply(step);
    if seen.pull.is_ready() {
        seen.ready_ms = Some(m.now_ms);
    }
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
            cmds.push(Cmd::Start(c.id.clone()));
        }
        ContainerPhase::Running | ContainerPhase::Dozing => {
            cmds.extend(crate::actions::address(c, m.fronted).map(Cmd::Open));
        }
        _ => {}
    }
}

fn on_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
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
        screens::on_go_to(m, key, cmds);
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
                // The page says a volume's size and the image's platform: read them (it wakes nothing).
                cmds.push(Cmd::Shelf);
                crate::logs::why(m, cmds);
            }
        }
        Key::Char('p') => {
            if let Some(p) = &mut m.pull {
                p.open = !p.open;
            }
        }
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
        Key::Char('r') if matches!(m.link, Link::Down(_)) => cmds.push(Cmd::Reconnect),
        Key::Char(d) => {
            if let Some(column) = Column::of_key(d) {
                m.sort = m.sort.pressed(column);
            }
        }
        _ => {}
    }
}
