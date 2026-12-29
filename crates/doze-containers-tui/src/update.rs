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
use doze_containers_view::container::GroupKind;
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
    let sizes = screens::sizes(&m);
    let filter = m.filter.text.clone();
    heard(&mut m, &msg);
    match msg {
        Msg::Key(key) if m.leaving => crate::leave::on_key(&mut m, key),
        Msg::Key(key) if matches!(m.link, Link::Down(_)) => {
            on_key_while_down(&mut m, key, &mut cmds)
        }
        Msg::Key(key) => on_key_while_up(&mut m, key, &mut cmds),
        // Only ever text: pasted anywhere else it would run as keys.
        Msg::Pasted(text) if typing_text(&m) && !m.leaving => {
            for c in text.chars().filter(|c| !c.is_control()) {
                on_key(&mut m, Key::Char(c), &mut cmds);
            }
        }
        Msg::Pasted(_) | Msg::Resize | Msg::Asked | Msg::Answered => {}
        Msg::Tick => on_tick(&mut m, &mut cmds),
        Msg::Snapshot(_) | Msg::Lost(_) => on_link(&mut m, msg, &mut cmds),
        Msg::Status(engine) => set_engine(&mut m, engine),
        Msg::Event(event) => on_event(&mut m, event, &mut cmds),
        Msg::Told(told) => take_told(&mut m, told),
        Msg::Stats(sample) => sampled(&mut m, sample, now_ms),
        Msg::Sampled { at_ms, sample } => sampled(&mut m, sample, at_ms),
        Msg::LogBegins { id } => {
            if let Some(logs) = m.logs.as_mut().filter(|l| l.id == id) {
                logs.read_again();
            }
        }
        Msg::LogLines { id, lines, skipped } => log_lines(&mut m, &id, lines, skipped),
        Msg::WhyLines { id, lines } => why_lines(&mut m, id, lines),
        Msg::LogEnded { id } => log_ended(&mut m, &id),
        Msg::FileRead { path, answer } => crate::stack::file_read(&mut m, &path, answer),
        Msg::Settings(view) => m.prefs.view = Some(view),
        Msg::Listed { id, path, answer } => crate::files::listed(&mut m, &id, &path, answer),
        Msg::Previewed {
            id,
            path,
            size,
            answer,
        } => crate::files::previewed(&mut m, (&id, &path), size, answer),
        Msg::Said(what) => match &mut m.logs {
            Some(logs) => logs.said = Some(what),
            None => {
                m.refused = None;
                m.said = Some((what, now_ms));
            }
        },
        Msg::StopAnswered { id } => m.stopping.retain(|s| *s != id),
        Msg::Done(cmd) => crate::leave::done(&mut m, &cmd),
        Msg::NothingToStop { id } => crate::actions::nothing_to_stop(&mut m, &id),
        Msg::Volumes(all) => screens::measured(&mut m, &all),
        Msg::Cleaned(went) => m.shelf.cleaned = Some((went, m.cleaning_from.take())),
        Msg::Refused(why) => {
            // What was refused may have been a stop: no row goes on saying that it stops.
            m.stopping.clear();
            m.said = None;
            m.refused = Some((why, now_ms));
            drop_the_headers_own(&mut m);
        }
    }
    crate::selection::keep(&mut m, &filter, &mut cmds);
    keep_shelf_row(&mut m);
    history::noted(&mut m);
    logs::beside(&mut m, &mut cmds);
    crate::files::beside(&mut m, &mut cmds);
    crate::stack::beside(&mut m, &mut cmds);
    crate::prefs::beside(&mut m, &mut cmds);
    screens::measure(&m, &sizes, &mut cmds);
    crate::leave::noted(&mut m, &cmds);
    (m, cmds)
}

/// Lines read for a container the person has since moved off answer nothing on screen: kept, they would stand in for
/// the selected one's, which would then read as having written nothing.
fn why_lines(m: &mut Model, id: String, lines: Result<Vec<String>, String>) {
    let shown = m.detailed().or(m.selected()).map(|c| c.id.as_str());
    if shown == Some(id.as_str()) {
        m.why = Some((id, lines));
    }
}

/// Keeps since when the engine owes an answer, and when it last said anything.
fn heard(m: &mut Model, msg: &Msg) {
    match msg {
        Msg::Asked => m.waiting = m.waiting.or(Some(m.now_ms)),
        Msg::Lost(_) => m.waiting = None,
        // The first reading is still owed, whatever else is answered.
        Msg::Status(_) | Msg::Answered | Msg::Event(_) | Msg::Stats(_) | Msg::Sampled { .. }
            if m.engine.is_none() => {}
        Msg::Snapshot(_)
        | Msg::Status(_)
        | Msg::Answered
        | Msg::Event(_)
        | Msg::Stats(_)
        | Msg::Sampled { .. } => {
            m.waiting = None;
            m.heard_ms = m.now_ms;
        }
        _ => {}
    }
}

/// What the projects' daemons say of their containers, laid over what the engine says.
fn take_told(m: &mut Model, told: Vec<(String, doze_containers_view::Told)>) {
    for (id, told) in told {
        if let Some(c) = m.containers.iter_mut().find(|c| c.id == id) {
            c.told = told;
        }
    }
}

/// The selected row of the table on screen stays in it as rows come and go; once a key has moved to an item, it
/// stays on that item.
fn keep_shelf_row(m: &mut Model) {
    let names = screens::shelf_names(m);
    let Some(held) = &m.shelf.on else {
        m.shelf.row = m.shelf.row.min(names.len().saturating_sub(1));
        return;
    };
    let at = names.iter().position(|n| n == held);
    m.shelf.row = at.unwrap_or_else(|| m.shelf.row.min(names.len().saturating_sub(1)));
    m.shelf.on = names.get(m.shelf.row).cloned();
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

/// The engine answers again, or no longer does.
fn on_link(m: &mut Model, msg: Msg, cmds: &mut Vec<Cmd>) {
    match msg {
        Msg::Snapshot(s) => {
            // What answers after a loss may be another engine: a question and a pull were the other's.
            if std::mem::replace(&mut m.link, Link::Up) != Link::Up {
                m.ask = None;
                m.known.pull = None;
            }
            m.retried = (0, 0);
            m.stats.clear();
            let now = m.now_ms;
            m.known.load(*s, now);
            let known = &mut m.known;
            doze_containers_view::restarting::tell(&mut known.containers, &known.notices);
            if m.containers
                .iter()
                .any(doze_containers_view::address::is_stacks)
            {
                cmds.push(Cmd::Tell);
            }
            settled(m, false);
            keep_shelf_row(m);
            crate::stack::reconnected(m);
        }
        Msg::Lost(why) => {
            m.stopping.clear();
            if m.link == Link::Up {
                m.retried = (0, m.now_ms);
            }
            m.link = Link::Down(why);
            m.stats.clear();
        }
        _ => {}
    }
}

/// How long the view waits before it tries the engine again by itself, after `tries` tries: one second, then
/// twice as long each time, at most fifteen.
fn retry_after_ms(tries: u32) -> u64 {
    (1000_u64 << tries.min(4)).min(15_000)
}

/// A key while the engine answers. A refusal is about the screen it was said on: it goes when that is left, and when a
/// key is answered with something else.
fn on_key_while_up(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    let on = |m: &Model| (std::mem::discriminant(&m.screen), m.logs.is_some());
    let (before, refused, said) = (on(m), m.refused.clone(), m.said.clone());
    on_key(m, key, cmds);
    let answered = m.said.is_some() && m.said != said;
    if (on(m) != before || answered) && m.refused == refused {
        m.refused = None;
    }
}

/// A key while nothing answers. One that changed nothing and asked for nothing is answered with why: no key is
/// ever met with silence.
fn on_key_while_down(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    // On every screen, not only the list.
    if key == Key::Char('r') && !typing_text(m) && m.sheet.is_none() && m.ask.is_none() {
        m.retried.1 = m.now_ms;
        cmds.push(Cmd::Reconnect);
        return;
    }
    let before = m.clone();
    on_key(m, key, cmds);
    let moves = matches!(
        key,
        Key::Up | Key::Down | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::Esc
    ) || matches!(key, Key::Char('j' | 'k' | 'g' | 'G'));
    if *m == before && cmds.is_empty() && !moves {
        m.said = None;
        m.refused = Some((top::WHILE_DOWN.to_owned(), m.now_ms));
    }
}

/// A sample of the meters taken at `at_ms`: the figures now, and the history's rates since the sample before.
fn sampled(m: &mut Model, sample: doze_containers_client::control::StatsView, at_ms: u64) {
    m.known.measured(&sample);
    history::sampled(m, &sample.containers, at_ms);
    m.stats = sample.containers;
}

fn on_tick(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let now = m.now_ms;
    let (tries, last) = m.retried;
    if matches!(m.link, Link::Down(_)) && now.saturating_sub(last) >= retry_after_ms(tries) {
        m.retried = (tries.saturating_add(1), now);
        cmds.push(Cmd::Reconnect);
    }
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
    let owed =
        m.waiting.is_some() || (m.hears() && now.saturating_sub(m.heard_ms) >= top::MISSED_MS);
    if owed && m.link == Link::Up {
        m.waiting = m.waiting.or(Some(now));
        if now.saturating_sub(m.knocked_ms) >= top::MISSED_MS {
            m.knocked_ms = now;
            cmds.push(Cmd::Knock);
        }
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
    let ended = |l: &&mut logs::Logs| l.id == c.id && !l.open;
    if c.phase != ContainerPhase::Running {
        return;
    }
    let Some(l) = m.logs.as_mut().filter(ended) else {
        return;
    };
    if !l.following {
        // What is being read stays; the rest is read when the person asks for it.
        l.behind = true;
        return;
    }
    l.forget();
    l.open = true;
    cmds.push(logs::read(m, &c.id));
}

/// An event: folded by the one fold every surface shares (`doze_containers_view::fold`), then what this screen
/// keeps of it beside the model (a wake's line, the rows that say they stop, a log followed again).
fn on_event(m: &mut Model, event: Event, cmds: &mut Vec<Cmd>) {
    let mut ended = false;
    if let EventKind::Container(c) = &event.kind {
        let had = m.containers.iter().find(|x| x.id == c.id);
        let moved = had.is_none_or(|had| had.phase != c.phase);
        if c.owner.stack().is_some() && moved {
            cmds.push(Cmd::Tell);
        }
        ended = moved && c.phase == ContainerPhase::Exited;
    }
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
            history::sampled(m, &sample.containers, event.at_ms);
            m.stats.clone_from(&sample.containers);
        }
        EventKind::Container(c) => {
            if matches!(c.phase, ContainerPhase::Exited | ContainerPhase::Created) {
                m.stopping.retain(|id| *id != c.id);
            }
            // "restarting web" is true until it runs again: then it has restarted, and the line says so.
            let restarting = format!("restarting {}", c.name);
            if c.phase == ContainerPhase::Running
                && m.said.as_ref().is_some_and(|(said, _)| *said == restarting)
            {
                m.said = Some((format!("{} restarted", c.name), m.now_ms));
            }
            follow_again(m, c, cmds);
            crate::stack::runs_again(m, c, cmds);
            if ended {
                logs::why_again(m, &c.id, cmds);
            }
        }
        EventKind::NeedsYou(n) if !n.cleared => logs::why_again(m, &n.subject, cmds),
        EventKind::ContainerRemoved { id } => {
            m.stopping.retain(|s| s != id);
            m.stats.retain(|s| s.id != *id);
            if let Some((_, stays)) = m.leaves.take_if(|(of, _)| of == id) {
                m.said = Some((stays, m.now_ms));
            }
        }
        _ => {}
    }
    if m.pulling().is_none() {
        m.pull_open = false;
    }
}

/// Lines of container `id`'s log: into the log on screen when it is that container's, else into the log of the
/// group whose screen reads it.
fn log_lines(m: &mut Model, id: &str, lines: Vec<String>, skipped: usize) {
    if let Some(logs) = m.logs.as_mut().filter(|l| l.id == id) {
        logs.skip(skipped);
        logs.add(lines);
    } else {
        crate::stack::log_lines(m, id, lines, skipped);
    }
}

/// The stream of container `id`'s log ended.
fn log_ended(m: &mut Model, id: &str) {
    if let Some(logs) = m.logs.as_mut().filter(|l| l.id == id) {
        logs.open = false;
    }
    crate::stack::log_ended(m, id);
}

/// Where the selection can stand in the list: on the heading of a project or a stack, or on a container.
#[derive(PartialEq)]
enum Stand {
    Heading(GroupKind),
    Row(String),
}

/// Moves the selection `by` places. A single step stops on a group's heading on its way; a longer move (a page,
/// the first, the last) lands on a container.
fn step(m: &mut Model, by: isize) {
    m.gone = None;
    let mut stands = Vec::new();
    for group in m.groups() {
        if group.kind != GroupKind::OnTheirOwn {
            stands.push(Stand::Heading(group.kind));
        }
        stands.extend(group.rows.into_iter().map(|r| Stand::Row(r.id)));
    }
    let here = match (&m.on_group, &m.selected) {
        (Some(kind), _) => Some(Stand::Heading(kind.clone())),
        (None, Some(id)) => Some(Stand::Row(id.clone())),
        (None, None) => None,
    };
    let row = |s: &Stand| matches!(s, Stand::Row(_));
    let first_row = stands.iter().position(row).unwrap_or(0);
    let at = here.and_then(|here| stands.iter().position(|s| *s == here));
    let at = at.unwrap_or(first_row);
    let last = stands.len().saturating_sub(1);
    let mut to = at.saturating_add_signed(by).min(last);
    if by.unsigned_abs() > 1 && !stands.get(to).is_some_and(row) {
        to = (to + 1).min(last);
    }
    match stands.into_iter().nth(to) {
        Some(Stand::Row(id)) => {
            m.on_group = None;
            m.selected = Some(id);
        }
        Some(Stand::Heading(kind)) => {
            // The keys that act on a container find none selected; its first one keeps the place in the list.
            m.selected = crate::stack::rows(m, &kind).first().map(|r| r.id.clone());
            m.on_group = Some(kind);
        }
        None => {}
    }
}

/// Whether what is pressed now is typed into something.
fn typing_text(m: &Model) -> bool {
    let in_logs = m.logs.as_ref().is_some_and(|l| l.search.typing);
    let question = matches!(
        m.ask,
        Some(screens::Ask::Volume { .. } | screens::Ask::CleanVolumes { .. })
    );
    in_logs
        || crate::stack::typing(m)
        || question
        || m.go_to.is_some()
        || m.prefs.edit.is_some()
        || m.palette.is_some()
        || m.filter.typing
        || m.shelf.filter.typing
}

/// How many rows a page key moves in a list.
pub(crate) const PAGE: isize = 10;

/// `[` and `]` on a container's details or its log: the one above or below it in the list, on the same view of it.
/// Whether that is what was on screen.
fn beside_it(m: &mut Model, down: bool, cmds: &mut Vec<Cmd>) -> bool {
    let in_logs = m
        .logs
        .as_ref()
        .filter(|l| !l.search.typing && l.id != logs::ENGINE);
    let on = match (in_logs, &m.screen) {
        (Some(l), _) => l.id.clone(),
        (None, Screen::Details { id, .. }) if m.logs.is_none() => id.clone(),
        _ => return false,
    };
    let shown = m.shown();
    let Some(at) = shown.iter().position(|s| *s == on) else {
        return true;
    };
    let to = if down {
        (at + 1).min(shown.len().saturating_sub(1))
    } else {
        at.saturating_sub(1)
    };
    let Some(id) = shown.get(to).filter(|id| **id != on).cloned() else {
        return true;
    };
    m.selected = Some(id.clone());
    if let Screen::Details { id: of, down, pane } = &mut m.screen {
        of.clone_from(&id);
        *down = 0;
        m.reveal = false;
        // The other one's files, from its top folder.
        if *pane == Pane::Files && m.logs.is_none() {
            crate::files::open(m, &id, cmds);
        }
        logs::why(m, cmds);
    }
    if m.logs.is_some() {
        cmds.push(Cmd::LogsStop);
        cmds.push(logs::read(m, &id));
        m.logs = Some(logs::Logs::new(&id));
    }
    true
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

fn on_enter(m: &mut Model, cmds: &mut Vec<Cmd>) {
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
        ContainerPhase::Exited | ContainerPhase::Created if m.link == Link::Up => {
            cmds.push(match route(c, StackVerb::On) {
                Some(ask) => Cmd::TurnOn { ask },
                None => Cmd::Start(c.id.clone()),
            });
        }
        ContainerPhase::Running | ContainerPhase::Dozing => {
            if let Some(a) = crate::actions::address(c, m.here) {
                cmds.push(Cmd::Open(a));
            } else {
                let why = doze_containers_view::names::nothing_to_open(c, m.here, &m.inv);
                m.said = Some((why, m.now_ms));
            }
        }
        _ => {}
    }
}

pub(crate) fn on_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    if key == Key::Interrupt {
        crate::leave::leave(m);
        return;
    }
    if m.sheet.is_some() {
        crate::sheet::on_key(m, key);
        return;
    }
    if m.palette.is_some() {
        palette::on_key(m, key, cmds);
        return;
    }
    if m.ask.is_some() {
        screens::on_ask(m, key, cmds);
        return;
    }
    if m.prefs.edit.is_some() {
        crate::prefs::on_edit(m, key, cmds);
        return;
    }
    // Over any view, where the window can show it.
    if key == Key::Jump {
        if m.size.is_none_or(|(w, h)| w >= 34 && h >= 7) {
            m.filter.typing = false;
            m.shelf.filter.typing = false;
            m.go_to = None;
            m.palette = Some(palette::Palette::open(m));
        }
        return;
    }
    if matches!(key, Key::Char('[' | ']')) && beside_it(m, key == Key::Char(']'), cmds) {
        return;
    }
    if m.logs.is_some() {
        logs::on_key(m, key, cmds);
        return;
    }
    if m.go_to.is_some() {
        screens::on_go_to(m, key);
        return;
    }
    if m.screen != Screen::Containers {
        screens::on_key(m, key, cmds);
        return;
    }
    if m.filter.typing {
        match key {
            Key::Up => step(m, -1),
            Key::Down => step(m, 1),
            _ => typing(&mut m.filter, key),
        }
        return;
    }
    if m.pull_open && !matches!(key, Key::Char('p' | ':' | '?')) {
        if matches!(key, Key::Esc | Key::Char('q')) {
            m.pull_open = false;
        }
        return;
    }
    if crate::stack::on_heading(m, key, cmds) {
        return;
    }
    if !crate::selection::missed(m, key) && !crate::actions::on_key(m, key, cmds) {
        on_table_key(m, key, cmds);
    }
}

/// A key of the table of containers that moves in it, opens something or wakes.
fn on_table_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) {
    match key {
        Key::Char('q') => crate::leave::leave(m),
        Key::Char('/') => m.filter.typing = true,
        Key::Char(':') => m.go_to = Some(String::new()),
        Key::Char('d') => {
            if let Some(id) = m.selected.clone() {
                m.reveal = false;
                m.back = None;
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
        Key::PageUp => step(m, -PAGE),
        Key::PageDown => step(m, PAGE),
        Key::Enter => on_enter(m, cmds),
        // A shell is the person's choice, and the legend says when it wakes: never offered for a stopped one.
        Key::Char('s') if m.link == Link::Up => {
            if let Some(c) = m.selected().cloned() {
                crate::actions::shell(m, &c, cmds);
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
                if !crate::draw::titled(m, column) {
                    m.said = Some((m.sort.said(), m.now_ms));
                }
            }
        }
        _ => {}
    }
}
