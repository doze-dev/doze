//! Leaving the view. What a key asked for in more than one request is done step by step from here: a restart is a stop
//! and then a start. Leaving between two of them would leave it half done, so the first `q` says what is still on
//! its way and what would come of it, a second one leaves, and the view leaves by itself once it is done.

use crate::draw::Pen;
use crate::model::Model;
use crate::msg::{Cmd, Key};
use doze_containers_view::container::GroupKind;
use doze_containers_view::files::base;
use doze_containers_view::top::actions as words;

/// Something that takes more than one request, until it is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnderWay {
    /// What was asked of the edge, which says it again once it is done or was refused.
    cmd: Cmd,
    /// What it is, and what becomes of it when the view is left now.
    said: String,
}

/// The name of container `id`.
fn name(m: &Model, id: &str) -> String {
    let c = m.containers.iter().find(|c| c.id == id);
    c.map_or_else(|| id.to_owned(), |c| c.name.clone())
}

/// The group on whose screen, or on whose heading, the person is.
fn group(m: &Model) -> Option<&GroupKind> {
    m.stack.as_ref().map(|s| &s.kind).or(m.on_group.as_ref())
}

/// Keeps those of `cmds` that leaving would cut in half.
pub(crate) fn noted(m: &mut Model, cmds: &[Cmd]) {
    for cmd in cmds {
        let said = match cmd {
            Cmd::Restart { id, .. } => words::half_restarted(&name(m, id)),
            Cmd::Each(steps) if steps.len() > 1 => {
                words::half_started(group(m).map_or("the group", GroupKind::label))
            }
            Cmd::SaveFile { path, .. } => words::half_saved(base(path)),
            _ => continue,
        };
        let cmd = cmd.clone();
        m.under_way.push(UnderWay { cmd, said });
    }
}

/// `cmd` is over, done or refused: the view that waited for it to leave does.
pub(crate) fn done(m: &mut Model, cmd: &Cmd) {
    if let Some(at) = m.under_way.iter().position(|u| u.cmd == *cmd) {
        m.under_way.remove(at);
    }
    m.quit |= m.leaving && m.under_way.is_empty();
}

/// The person leaves: at once when nothing is cut off by it.
pub(crate) fn leave(m: &mut Model) {
    if m.under_way.is_empty() {
        m.quit = true;
    } else {
        m.leaving = true;
    }
}

/// A key while the view says what is under way: `q` once more leaves, any other stays.
pub(crate) fn on_key(m: &mut Model, key: Key) {
    if matches!(key, Key::Char('q') | Key::Interrupt) {
        m.quit = true;
    }
    m.leaving = false;
}

/// Says it over the last rows, whatever screen is on.
pub(crate) fn draw(m: &Model, pen: &mut Pen<'_>) {
    let said: Vec<&str> = m.under_way.iter().map(|u| u.said.as_str()).collect();
    crate::draw_screens::ask(&words::leave_question(&said), pen);
}
