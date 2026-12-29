//! What the person points at stays what it is. A container that is made anew (Compose does it for every change) has
//! another id and the same name: the selection goes with the name. When what was selected is gone, the row now in its
//! place is selected so that the list does not jump, but the next key meant the one that has gone, and does nothing
//! to the one there now.

use crate::model::Model;
use crate::msg::{Cmd, Key};
use crate::screens::{Ask, Screen};
use doze_containers_view::Container;
use doze_containers_view::top::actions as words;
use doze_containers_view::top::details::Pane;

/// The selected container went, or the filter no longer shows it, and another one stands in its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Gone {
    /// The id of the one that went.
    id: String,
    /// The name of the one that went.
    name: String,
    /// The id of the one selected since.
    now: String,
}

/// The ids that the person points at: in the list, on a container's own screen, on a group's screen.
fn pointed(m: &Model) -> Vec<String> {
    let detailed = match &m.screen {
        Screen::Details { id, .. } => Some(id),
        _ => None,
    };
    let picked = m.stack.as_ref().and_then(|s| s.picked.as_ref());
    let all = [m.selected.as_ref(), detailed, picked];
    all.into_iter().flatten().cloned().collect()
}

/// The container that has the name which `id` had, now that `id` is no more.
fn heir(m: &Model, id: &str) -> Option<String> {
    if m.containers.iter().any(|c| c.id == id) {
        return None;
    }
    let (_, name) = m.pointed.iter().find(|(of, _)| of == id)?;
    let found = m.containers.iter().find(|c| c.name == *name);
    found.map(|c| c.id.clone())
}

/// After every message: what is pointed at follows its name, a question about one that has gone goes with it, and the
/// selection stands on a row that is shown. A heading stays selected while its group is shown. `filter`: what the list
/// was filtered by before the message.
pub(crate) fn keep(m: &mut Model, filter: &str, cmds: &mut Vec<Cmd>) {
    if let Some(Ask::Container { id } | Ask::Sure { id, .. }) = &m.ask
        && !m.containers.iter().any(|c| c.id == *id)
    {
        m.ask = None;
    }
    if let Some(new) = m.selected.as_ref().and_then(|id| heir(m, id)) {
        m.selected = Some(new);
    }
    if let Screen::Details { id, .. } = &m.screen
        && let Some(new) = heir(m, id)
    {
        let (id, pane, down) = (new, Pane::Facts, 0);
        m.screen = Screen::Details { id, pane, down };
        crate::logs::why(m, cmds);
    }
    let picked = m.stack.as_ref().and_then(|s| s.picked.as_ref());
    if let Some(new) = picked.and_then(|id| heir(m, id))
        && let Some(s) = &mut m.stack
    {
        s.picked = Some(new);
    }
    if let Some(kind) = &m.on_group
        && !m.groups().iter().any(|g| g.kind == *kind)
    {
        m.on_group = None;
    }
    keep_row(m, filter);
    m.pointed = pointed(m)
        .into_iter()
        .filter_map(|id| {
            let now = m.containers.iter().find(|c| c.id == id);
            let before = m.pointed.iter().find(|(of, _)| *of == id);
            let name = now.map(|c| &c.name).or(before.map(|(_, name)| name))?;
            Some((id, name.clone()))
        })
        .collect();
}

/// The selection stays on its container while that is shown; when it goes, the one now in its place is selected. One
/// that a new filter hides was let go by the person who typed it.
fn keep_row(m: &mut Model, filter: &str) {
    let shown = m.shown();
    // It is there again, made anew after a moment or in the state that the filter asks for: the selection had only been
    // waiting for it.
    let back = m.gone.as_ref().and_then(|g| {
        let is = |c: &&Container| (c.id == g.id || c.name == g.name) && shown.contains(&c.id);
        m.containers.iter().find(is).map(|c| c.id.clone())
    });
    if back.is_some()
        && let Some(gone) = m.gone.take()
        && m.selected.as_ref() == Some(&gone.now)
    {
        m.selected = back;
    }
    let on = |id: &String| shown.iter().position(|s| s == id);
    if let Some(at) = m.selected.as_ref().and_then(on) {
        m.selected_at = at;
        return;
    }
    let at = m.selected_at.min(shown.len().saturating_sub(1));
    let now = shown.get(at).cloned();
    let before = m.selected.take();
    let is_there = |id: &String| m.containers.iter().any(|c| c.id == *id);
    let went = before.filter(|id| !is_there(id) || m.filter.text == filter);
    let was = went.and_then(|id| m.pointed.iter().find(|(of, _)| *of == id));
    if let (Some((id, name)), Some(now), None) = (was, &now, &m.on_group) {
        // The first that went is the one that was chosen, however many go after it.
        let (id, name) = match m.gone.take() {
            Some(first) => (first.id, first.name),
            None => (id.clone(), name.clone()),
        };
        let now = now.clone();
        m.gone = Some(Gone { id, name, now });
    }
    m.selected = now;
}

/// Whether `key` would do something to the selected container that was meant for the one which has gone: it is said,
/// and the next key is for the one there now.
pub(crate) fn missed(m: &mut Model, key: Key) -> bool {
    let acts = matches!(
        key,
        Key::Enter | Key::Backspace | Key::Char('x' | 'R' | 'z' | 's' | 'c' | 'C')
    );
    if !acts || m.on_group.is_some() {
        return false;
    }
    let Some(gone) = m
        .gone
        .take()
        .filter(|g| m.selected.as_ref() == Some(&g.now))
    else {
        return false;
    };
    let now = m.selected().map(|c| c.name.clone()).unwrap_or_default();
    let hidden = m.containers.iter().any(|c| c.id == gone.id);
    let said = match hidden {
        true => words::is_hidden(&gone.name, &now),
        false => words::has_gone(&gone.name, &now),
    };
    m.said = None;
    m.refused = Some((said, m.now_ms));
    true
}
