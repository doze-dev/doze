//! One container in the live view: the container page's facts ([`crate::page`]) as rows
//! under their keys, with its state at the right of the first line. Nothing is said here that the page does not
//! say; what the board drew and the engine has no source for (who started it, a docker command to copy) is not
//! shown.

use super::Key;
use crate::Container;
use crate::container::Row;
use crate::page::{self, About, Fact};
use crate::text::Line;
use doze_containers_proto::control::VmPhase;

/// What the details screen says of one container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Details {
    /// `· asleep 2h5m`: the mark, the state word and how long it has been so.
    pub state: Line,
    /// `postgres:17 · compose project shop, service db · created 2 days ago`.
    pub about: String,
    /// The state card's sentence: why it is so and what changes it.
    pub sentence: String,
    /// Each fact under its key (`address`, `volume`, `sleeps`, `woken`, `last woken by`, `memory`, `image`,
    /// `health`), its quiet note after it.
    pub rows: Vec<(String, Line)>,
}

fn row(f: &Fact) -> (String, Line) {
    let value = Line::of(f.v.clone());
    let value = if f.note.is_empty() {
        value
    } else {
        let set_off = if f.v == "-" { "" } else { "· " };
        value.dim(format!(" {set_off}{}", f.note))
    };
    (f.k.to_lowercase(), value)
}

/// The details of `c`.
#[must_use]
pub fn details(c: &Container, a: &About<'_>) -> Details {
    let p = page::page(c, a);
    let age = Row::of(c, a.now_ms, a.here).age;
    Details {
        state: Line::new()
            .span(p.mark.tone, format!("{} {}", p.mark.glyph, p.state))
            .span(p.mark.tone, format!(" {age}")),
        about: p.sub,
        sentence: p.sentence,
        rows: p
            .reach
            .iter()
            .chain(&p.sleep)
            .chain(&p.vitals)
            .map(row)
            .collect(),
    }
}

/// What the screen shows under the first line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pane {
    /// The facts.
    #[default]
    Facts,
    /// Its environment, as it was asked for at create.
    Env,
    /// Everything the engine keeps of it, as JSON.
    Inspect,
    /// Its files, read from the container ([`super::files`]).
    Files,
}

/// The environment a container was made with, one variable a line; what to say when it has none.
#[must_use]
pub fn env(c: &Container) -> Vec<String> {
    if c.request.env.is_empty() {
        return vec![
            "no environment was set when it was made (the image's own is not shown here)"
                .to_owned(),
        ];
    }
    c.request.env.clone()
}

/// The screen's keys: the log and a shell as the table offers them, then its own panes.
#[must_use]
pub fn legend(c: &Container, vm: Option<VmPhase>, pane: Pane, here: crate::Here) -> Vec<Key> {
    let key = |key, does: &str| Key {
        key,
        does: does.to_owned(),
    };
    let mut keys = vec![key("l", "logs")];
    if let Some(does) = super::shell_key(c, vm) {
        keys.push(key("s", &does));
    }
    keys.push(key("e", if pane == Pane::Env { "facts" } else { "env" }));
    keys.push(key(
        "i",
        if pane == Pane::Inspect {
            "facts"
        } else {
            "full inspect (json)"
        },
    ));
    // Beside the facts only: on a text pane the row is for that pane's own keys (`v` shows its secrets).
    if pane == Pane::Facts {
        keys.push(key("f", "files"));
    }
    // What is done to it from the list is done from here, by the same keys.
    if super::actions::can_stop(c) {
        keys.push(key("x", super::actions::stop_word(c)));
        keys.push(key("R", "restart"));
    } else {
        if super::actions::can_end(c) {
            keys.push(key("x", super::actions::stop_word(c)));
        }
        keys.push(key("⌫", "remove"));
    }
    if crate::address::of(c, here).is_some() {
        keys.push(key("c", "copy address"));
    }
    keys.push(key("esc", "back"));
    keys
}
