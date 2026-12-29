//! A Compose project or a doze stack on a screen of its own: which of its three parts the keys act on (its
//! services, its file, the log of all of them in time order), what was read of the file and the logs, and the keys.
//! It is opened with ⏎ on the group's heading in the list, or by its name in the search box.
//!
//! Reading is all it does by itself: the file is read from this machine's disk and every member's kept log from
//! the engine, neither of which wakes anything. What is done to all members (`a`, `z`, `x`) is what a single
//! container's keys do, one member after another.

use crate::logs::{Logs, Took};
use crate::model::{Link, Model};
use crate::msg::{Cmd, Key};
use crate::screens::{Ask, Screen};
use crate::update::PAGE;
use doze_containers_client::control::{ContainerPhase, VmPhase};
use doze_containers_view::Container;
use doze_containers_view::Line;
use doze_containers_view::container::GroupKind;
use doze_containers_view::logs as log_words;
use doze_containers_view::stack::{StackVerb, route};
use doze_containers_view::top::details::Pane;
use doze_containers_view::top::stack::{self as words, Part, Source};
use doze_containers_view::top::{self, Table, TopRow};

/// The id the merged log is kept under: no container has it.
const MERGED: &str = "\u{1}group";

/// What is known of the group's file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileBody {
    /// It is being read from the disk.
    Reading,
    /// Its text, line by line, safe to draw.
    Text(Vec<String>),
    /// There is no text: why, in sentences (no file is named, or the one named could not be read).
    Said(Vec<Line>),
}

/// Where the person is on a group's screen, and what has been read for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stack {
    /// The group.
    pub kind: GroupKind,
    /// The part the keys act on.
    pub focus: Part,
    /// The selected service: its row in the list's order now.
    pub row: usize,
    /// The selected service itself, by id, so the selection stays on it when the list's sort moves the rows.
    pub(crate) picked: Option<String>,
    /// The service that was picked went, and the person has not moved or been told since.
    pub(crate) gone: Option<crate::selection::Gone>,
    /// The files the group names, and which of them is shown.
    pub files: Vec<String>,
    /// The one shown.
    pub file_at: usize,
    /// What it holds.
    pub file: FileBody,
    /// How many lines down the file stands.
    pub file_down: usize,
    /// The log of all members, in time order, each line with its service in front.
    pub logs: Logs,
    /// How wide the service's column is in front of the kept lines.
    pub(crate) named: usize,
    /// The members whose logs are being read; none while the screen is not the one shown.
    pub(crate) reading: Vec<String>,
    /// The members whose stream has ended: asleep, stopped, or gone.
    pub(crate) ended: Vec<String>,
    /// The members that have written a line since the screen opened.
    pub(crate) spoke: Vec<String>,
}

/// The group's rows as the list has them, every member whatever the list's filter, in the list's order.
#[must_use]
pub(crate) fn rows(m: &Model, kind: &GroupKind) -> Vec<TopRow> {
    let groups = top::groups(&Table {
        containers: &m.containers,
        stats: &m.stats,
        stopping: &m.stopping,
        filter: "",
        sort: m.sort,
        inv: &m.inv,
        now_ms: m.now_ms,
        here: m.here,
    });
    let found = groups.into_iter().find(|g| g.kind == *kind);
    found.map(|g| g.rows).unwrap_or_default()
}

/// The group's members, in the order of its rows.
#[must_use]
pub(crate) fn members<'a>(m: &'a Model, kind: &GroupKind) -> Vec<&'a Container> {
    let by_id = |id: &String| m.containers.iter().find(|c| c.id == *id);
    let ids: Vec<String> = rows(m, kind).into_iter().map(|r| r.id).collect();
    ids.iter().filter_map(by_id).collect()
}

/// How wide the service's column is in front of the merged log's lines.
fn named(members: &[&Container]) -> usize {
    let longest = members.iter().map(|c| words::service(c).chars().count());
    longest.max().unwrap_or(0).clamp(3, words::NAMED)
}

/// Opens the screen of the group `kind`. Its file is read from the disk; the logs follow once it is shown.
pub(crate) fn open(m: &mut Model, kind: GroupKind, cmds: &mut Vec<Cmd>) {
    let mut stack = Stack {
        kind: kind.clone(),
        focus: Part::Services,
        row: 0,
        picked: None,
        gone: None,
        files: Vec::new(),
        file_at: 0,
        file: FileBody::Reading,
        file_down: 0,
        logs: Logs::new(MERGED),
        named: 0,
        reading: Vec::new(),
        ended: Vec::new(),
        spoke: Vec::new(),
    };
    match words::source(&kind, &members(m, &kind)) {
        Source::Compose(named) => {
            cmds.extend(named.first().map(|path| Cmd::ReadFile(path.clone())));
            stack.files = named;
        }
        Source::Unknown(why) => stack.file = FileBody::Said(why),
    }
    m.stack = Some(stack);
    m.back = None;
    m.screen = Screen::Stack(kind);
}

/// What the disk said of the file `path`: kept when it is the one shown.
pub(crate) fn file_read(m: &mut Model, path: &str, answer: Result<String, String>) {
    let shown = |s: &&mut Stack| s.files.get(s.file_at).is_some_and(|p| p == path);
    let Some(s) = m.stack.as_mut().filter(shown) else {
        return;
    };
    s.file_down = 0;
    s.file = match answer {
        Ok(text) => FileBody::Text(text.lines().map(log_words::clean).collect()),
        Err(why) => FileBody::Said(words::not_readable(path, &why)),
    };
}

/// Lines of the log of container `id`: merged in when it is a member being read. Whether it was.
pub(crate) fn log_lines(m: &mut Model, id: &str, lines: Vec<String>, skipped: usize) -> bool {
    let reading = |s: &&Stack| s.reading.iter().any(|r| r == id);
    let Some(kind) = m.stack.as_ref().filter(reading).map(|s| s.kind.clone()) else {
        return false;
    };
    let members = members(m, &kind);
    let width = m.stack.as_ref().map_or(0, |s| s.named);
    let Some(service) = members
        .iter()
        .find(|c| c.id == id)
        .map(|c| words::service(c))
    else {
        return true;
    };
    if let Some(s) = &mut m.stack {
        if !lines.is_empty() && !s.spoke.iter().any(|r| r == id) {
            s.spoke.push(id.to_owned());
        }
        s.logs.skip(skipped);
        s.logs.merge(&service, width, lines);
    }
    true
}

/// The stream of member `id` ended: it sleeps or stopped. It is read again when it next runs.
pub(crate) fn log_ended(m: &mut Model, id: &str) {
    if let Some(s) = &mut m.stack
        && s.reading.iter().any(|r| r == id)
        && !s.ended.iter().any(|r| r == id)
    {
        s.ended.push(id.to_owned());
    }
}

/// A member whose stream had ended runs again: its log is read again from its kept end (what is there already is
/// not kept twice), whether or not the person is at the log's end. Reading wakes nothing; this only follows a wake
/// that happened.
pub(crate) fn runs_again(
    m: &mut Model,
    c: &doze_containers_client::control::ContainerView,
    cmds: &mut Vec<Cmd>,
) {
    let Some(s) = &mut m.stack else { return };
    let ended = s.ended.iter().position(|id| *id == c.id);
    if let (Some(at), ContainerPhase::Running) = (ended, c.phase) {
        s.ended.remove(at);
        cmds.push(Cmd::LogsAlso {
            id: c.id.clone(),
            framed: !c.request.tty,
        });
    }
}

/// The engine answers again after it did not: every stream ended with the connection, so all are read again.
pub(crate) fn reconnected(m: &mut Model) {
    if let Some(s) = &mut m.stack {
        s.reading.clear();
    }
}

/// After every message: the screen's state goes when the screen is left for good; while it is shown, the logs of
/// its members as they are now are the ones read; while something else is shown over it (a member's details, a
/// log), they are not.
pub(crate) fn beside(m: &mut Model, cmds: &mut Vec<Cmd>) {
    let on = matches!(&m.screen, Screen::Stack(_));
    let kept = on || matches!(&m.back, Some(Screen::Stack(_)));
    let Some(kind) = m.stack.as_ref().map(|s| s.kind.clone()).filter(|_| kept) else {
        if m.stack.take().is_some_and(|s| !s.reading.is_empty()) {
            cmds.push(Cmd::LogsStop);
        }
        return;
    };
    let shown = on && m.logs.is_none();
    let ids: Vec<(String, bool)> = members(m, &kind)
        .iter()
        .map(|c| (c.id.clone(), !c.request.tty))
        .collect();
    let single_log = m.logs.is_some();
    let width = named(&members(m, &kind));
    let answering = m.link == Link::Up;
    let Some(s) = &mut m.stack else { return };
    keep_selection(s, &ids);
    if !shown {
        // A log opened over the screen has closed these streams already (one log is read at a time).
        if !s.reading.is_empty() && !single_log {
            cmds.push(Cmd::LogsStop);
        }
        s.reading.clear();
        return;
    }
    if answering && !ids.is_empty() && !same_members(&s.reading, &ids) {
        s.reading = ids.iter().map(|(id, _)| id.clone()).collect();
        s.ended.clear();
        // Every kept log is read again from its end. Lines kept under another width of the service's column
        // would stand out of line and be taken for new ones, so they go and are read again.
        if s.named != width {
            s.logs.forget();
            s.named = width;
        }
        cmds.push(Cmd::GroupLogs(ids));
    }
}

/// Whether the logs being read are those of exactly these members, whatever their order: the list's sort moves the
/// rows every sample when it is by CPU or memory, and that is no reason to close every stream and read again.
fn same_members(reading: &[String], ids: &[(String, bool)]) -> bool {
    reading.len() == ids.len() && ids.iter().all(|(id, _)| reading.contains(id))
}

/// Puts the selection's row where its service is now; a service that has gone leaves the row where it was, on
/// whichever service is there.
fn keep_selection(s: &mut Stack, ids: &[(String, bool)]) {
    let at = |id: &String| ids.iter().position(|(have, _)| have == id);
    s.row = match s.picked.as_ref().and_then(at) {
        Some(row) => row,
        None => s.row.min(ids.len().saturating_sub(1)),
    };
    s.picked = ids.get(s.row).map(|(id, _)| id.clone());
}

/// The rows the merged log and the file have in the window.
fn rooms(m: &Model, s: &Stack) -> (usize, usize) {
    let Some((w, h)) = m.size else { return (1, 1) };
    let window = ratatui_core::layout::Rect::new(0, 0, w, h);
    let layout = crate::draw_stack::layout(window, s.focus, rows(m, &s.kind).len());
    let rows =
        |r: Option<ratatui_core::layout::Rect>| r.map_or(1, |r| usize::from(r.height).max(1));
    (rows(layout.logs), rows(layout.file))
}

/// `a`: the stopped members are started, each after the ones it waits for; when none is stopped, the sleeping
/// ones are woken.
fn all_up(m: &mut Model, kind: &GroupKind, cmds: &mut Vec<Cmd>) {
    // Not into an engine that could not wake: `r` is the key for that.
    if m.vm() == Some(VmPhase::Failed) {
        return;
    }
    let members = members(m, kind);
    let Some((word, who)) = words::up(&members) else {
        m.said = Some((words::nothing_to("up", kind.label()), m.now_ms));
        return;
    };
    let each: Vec<Cmd> = who
        .iter()
        .map(|c| match route(c, StackVerb::On) {
            Some(ask) => Cmd::TurnOn { ask },
            None => Cmd::Start(c.id.clone()),
        })
        .collect();
    let said = words::going_up(word, each.len(), kind.label());
    m.refused = None;
    m.said = Some((said, m.now_ms));
    cmds.push(Cmd::Each(each));
}

/// `z`: the awake members that a connection would wake again are put to sleep; the others are said.
fn all_sleep(m: &mut Model, kind: &GroupKind, cmds: &mut Vec<Cmd>) {
    let members = members(m, kind);
    let (sleeps, stays) = words::to_sleep(&members, m.here);
    if sleeps.is_empty() && stays.is_empty() {
        m.said = Some((words::nothing_to("sleep", kind.label()), m.now_ms));
        return;
    }
    let each: Vec<Cmd> = sleeps
        .iter()
        .map(|c| match route(c, StackVerb::Sleep) {
            Some(ask) => Cmd::TurnOn { ask },
            None => Cmd::Sleep(c.id.clone()),
        })
        .collect();
    let said = words::going_to_sleep(each.len(), kind.label(), &stays);
    m.refused = None;
    m.said = Some((said, m.now_ms));
    if !each.is_empty() {
        cmds.push(Cmd::Together(each));
    }
}

/// `x`: asks before every member is stopped.
fn ask_stop(m: &mut Model, kind: &GroupKind) {
    if words::to_stop(&members(m, kind)).is_empty() {
        m.said = Some((words::nothing_to("stop", kind.label()), m.now_ms));
    } else {
        m.ask = Some(Ask::StopAll { kind: kind.clone() });
    }
}

/// The names of the members a yes to the question would stop, dependants first.
pub(crate) fn would_stop(m: &Model, kind: &GroupKind) -> Vec<String> {
    let members = members(m, kind);
    let stops = words::to_stop(&members);
    stops.iter().map(|c| c.name.clone()).collect()
}

/// A yes to the question: every member that is not stopped is, all asked at once, so that leaving the view leaves none
/// of them running; a doze stack's are turned off by their stack.
pub(crate) fn stop_all(m: &mut Model, kind: &GroupKind, cmds: &mut Vec<Cmd>) {
    let members = members(m, kind);
    let stops = words::to_stop(&members);
    let each: Vec<Cmd> = stops
        .iter()
        .map(|c| match route(c, StackVerb::Off) {
            Some(ask) => Cmd::TurnOff {
                id: c.id.clone(),
                ask,
            },
            None => Cmd::Stop(c.id.clone()),
        })
        .collect();
    let ids: Vec<String> = stops.iter().map(|c| c.id.clone()).collect();
    for id in ids {
        if !m.stopping.contains(&id) {
            m.stopping.push(id);
        }
    }
    if !each.is_empty() {
        cmds.push(Cmd::Together(each));
    }
}

/// A key while the services have the keys.
fn on_services(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) -> bool {
    if key == Key::Enter && crate::selection::missed_service(m) {
        return true;
    }
    let Some(s) = &mut m.stack else { return false };
    let kind = s.kind.clone();
    let ids: Vec<String> = rows(m, &kind).into_iter().map(|r| r.id).collect();
    let last = ids.len().saturating_sub(1);
    let answering = m.link == Link::Up;
    let Some(s) = &mut m.stack else { return false };
    let before = s.row;
    match key {
        Key::Down | Key::Char('j') => s.row = (s.row + 1).min(last),
        Key::Up | Key::Char('k') => s.row = s.row.saturating_sub(1),
        Key::PageDown => s.row = (s.row + PAGE.unsigned_abs()).min(last),
        Key::PageUp => s.row = s.row.saturating_sub(PAGE.unsigned_abs()),
        Key::Home | Key::Char('g') => s.row = 0,
        Key::End | Key::Char('G') => s.row = last,
        _ => {}
    }
    s.picked = ids.get(s.row).cloned();
    let moves = matches!(
        key,
        Key::Down | Key::Up | Key::PageDown | Key::PageUp | Key::Home | Key::End
    ) || matches!(key, Key::Char('j' | 'k' | 'g' | 'G'));
    debug_assert!(moves || s.row == before);
    if moves {
        s.gone = None;
    }
    match key {
        _ if moves => {}
        Key::Char('l') => s.focus = Part::Logs,
        Key::Char('f') => s.focus = Part::File,
        Key::Esc => m.screen = Screen::Containers,
        Key::Enter => {
            if let Some(id) = ids.get(s.row).cloned() {
                m.back = Some(Screen::Stack(kind));
                m.selected = Some(id.clone());
                m.reveal = false;
                let (pane, down) = (Pane::Facts, 0);
                m.screen = Screen::Details { id, pane, down };
                crate::logs::why(m, cmds);
            }
        }
        Key::Char('a') if answering => all_up(m, &kind, cmds),
        Key::Char('z') if answering => all_sleep(m, &kind, cmds),
        Key::Char('x') if answering => ask_stop(m, &kind),
        _ => return false,
    }
    true
}

/// A key while the file has the keys.
fn on_file(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) -> bool {
    let Some(s) = &m.stack else { return false };
    let lines = match &s.file {
        FileBody::Text(lines) => lines.len(),
        _ => 0,
    };
    let most = match m.size {
        Some(_) => lines.saturating_sub(files_rows(lines, rooms(m, s).1)),
        None => usize::MAX,
    };
    let page = PAGE.unsigned_abs();
    let Some(s) = &mut m.stack else { return false };
    match key {
        Key::Down | Key::Char('j') => s.file_down = s.file_down.saturating_add(1).min(most),
        Key::Up | Key::Char('k') => s.file_down = s.file_down.min(most).saturating_sub(1),
        Key::PageDown => s.file_down = s.file_down.saturating_add(page).min(most),
        Key::PageUp => s.file_down = s.file_down.min(most).saturating_sub(page),
        Key::Home | Key::Char('g') => s.file_down = 0,
        Key::End | Key::Char('G') => s.file_down = most,
        Key::Char('l') => s.focus = Part::Logs,
        Key::Char('f') if s.files.len() > 1 => {
            s.file_at = (s.file_at + 1) % s.files.len();
            s.file = FileBody::Reading;
            s.file_down = 0;
            cmds.extend(s.files.get(s.file_at).map(|p| Cmd::ReadFile(p.clone())));
        }
        Key::Esc | Key::Char('q') => s.focus = Part::Services,
        _ => return false,
    }
    true
}

/// The rows a file's text has in `room` rows: one fewer when it does not fit, for the note of what is out of sight.
pub(crate) fn files_rows(lines: usize, room: usize) -> usize {
    if lines > room {
        room.saturating_sub(1)
    } else {
        room
    }
}

/// A key while the merged log has the keys: a log's own keys, and the way back to the services.
fn on_logs(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) -> bool {
    let Some(s) = &m.stack else { return false };
    let room = rooms(m, s).0;
    let Some(s) = &mut m.stack else { return false };
    match s.logs.key(key, room) {
        Took::Done => true,
        Took::Leave => {
            s.focus = Part::Services;
            true
        }
        Took::Save => {
            cmds.push(Cmd::SaveLog {
                file: log_words::file_name(s.kind.label()),
                lines: s.logs.lines.iter().cloned().collect(),
            });
            true
        }
        // The logs of no member are being read, as far as the screen knows: all are, again (`beside`). What is there
        // already is not kept twice.
        Took::Again => {
            s.reading.clear();
            true
        }
        Took::Nothing => false,
    }
}

/// A key on the group's screen. Whether it was the screen's: one that was not goes on to the keys every screen
/// has (the `:` line, the sheet of keys, what is done to the engine).
pub(crate) fn on_key(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) -> bool {
    let Some(s) = &m.stack else {
        // The screen without its state: nothing to act on but the way back.
        m.screen = Screen::Containers;
        return true;
    };
    match s.focus {
        Part::Services => on_services(m, key, cmds),
        Part::File => on_file(m, key, cmds),
        Part::Logs => on_logs(m, key, cmds),
    }
}

/// A key while a group's heading is selected in the list. Whether it was the heading's: moving, filtering and
/// leaving are the list's own. A key that acts on a container says that none is selected.
pub(crate) fn on_heading(m: &mut Model, key: Key, cmds: &mut Vec<Cmd>) -> bool {
    let Some(kind) = m.on_group.clone() else {
        return false;
    };
    match key {
        Key::Enter | Key::Char('d') => open(m, kind, cmds),
        Key::Char('l') => {
            open(m, kind, cmds);
            if let Some(s) = &mut m.stack {
                s.focus = Part::Logs;
            }
        }
        Key::Char('x' | 'R' | 'z' | 'c' | 'C' | 's') | Key::Backspace => {
            m.said = None;
            m.refused = Some((words::on_heading(&kind), m.now_ms));
        }
        _ => return false,
    }
    true
}

/// Whether what is typed goes into the merged log's search.
pub(crate) fn typing(m: &Model) -> bool {
    let searching = |s: &Stack| s.focus == Part::Logs && s.logs.search.typing;
    matches!(m.screen, Screen::Stack(_)) && m.stack.as_ref().is_some_and(searching)
}

/// The members that have written nothing kept, by their service: said under the merged log.
pub(crate) fn quiet(m: &Model, s: &Stack) -> Vec<String> {
    let members = members(m, &s.kind);
    let silent = members.iter().filter(|c| !s.spoke.contains(&c.id));
    silent.map(|c| words::service(c)).collect()
}
