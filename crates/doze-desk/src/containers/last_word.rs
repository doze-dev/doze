//! What the pages show of an engine that does not answer is the last it said: each state as it was, with no countdown and
//! nothing to press that would be sent to nobody.

use doze_display as words;

use super::ListPage;
use super::state::EngineState;
use super::tab::ContainerPage;
use crate::overview::{Look, Row};

/// Why what would be sent to it cannot be pressed.
pub const NOT_ANSWERED: &str = "the containers engine does not answer";

/// What is said to who asks something of it all the same.
pub const NOT_SENT: &str = "the containers engine does not answer, so nothing was sent";

/// What is said to a yes to a question from before the engine was read again.
pub const READ_AGAIN: &str = "doze lost the containers engine and found it again since this was asked, so nothing was done: ask it again";

impl EngineState {
    /// Whether what is known of it is only the last it said.
    #[must_use]
    pub fn is_last_word(&self) -> bool {
        self.hangs_since.is_some()
    }
}

/// The Containers page `p` of `e`. A shared container's row is of its daemon, which answers.
pub fn list(p: &mut ListPage, e: &EngineState) {
    if !e.is_last_word() {
        return;
    }
    p.summary = counted(&p.summary);
    for g in &mut p.groups {
        g.sub = counted(&g.sub);
        if let Some(p) = &mut g.project {
            p.awake = counted(&p.awake);
            (p.start, p.stop, p.busy) = (Vec::new(), Vec::new(), None);
            p.silent = true;
        }
        g.rows
            .iter_mut()
            .filter(|r| r.shared.is_empty())
            .for_each(row);
    }
}

fn row(r: &mut Row) {
    r.look = Look {
        word: was(r.look.word).unwrap_or(r.look.word),
        tone: "dim",
        ..r.look
    };
    r.because.clear();
    r.because_tone = "dim";
    (r.trouble, r.frozen, r.doing) = (false, true, "");
}

/// One container's page.
pub fn page(p: &mut ContainerPage, e: &EngineState) {
    if !e.is_last_word() {
        return;
    }
    for word in [&mut p.pill, &mut p.page.card] {
        if let Some(said) = was(&word.to_lowercase()) {
            said.clone_into(word);
        }
    }
    p.page.card = super::settings::capital(&p.page.card);
    "When it last answered.".clone_into(&mut p.page.sentence);
    p.dot = "z";
    p.sleep.clear();
    p.page.verbs.clear();
    p.busy = None;
}

/// The state `word` as what it was; `None` for one that lasts without the engine (`stopped`, `exited (1)`).
fn was(word: &str) -> Option<&'static str> {
    if word == "starting" {
        return Some("was starting");
    }
    let look = words::Look::ALL.into_iter().find(|l| l.word() == word)?;
    let was = look.was().word();
    (was != look.word()).then_some(was)
}

/// A filter's count of those in the state `word`: `4 were awake`; one that lasts without the engine as always.
pub(super) fn chip(word: &str, n: usize) -> String {
    let lower = word.to_lowercase();
    match (was(&lower), n) {
        (None, _) => format!("{word} {n}"),
        (Some(_), 1) => format!("1 was {lower}"),
        (Some(_), _) => format!("{n} were {lower}"),
    }
}

/// `4 awake · 1 asleep` as what it was.
fn counted(said: &str) -> String {
    let awake = words::Look::Awake.word();
    let part = |part: &str| match part.strip_suffix(awake).map(str::trim_end) {
        Some("1") => format!("1 was {awake}"),
        Some(n) if n.ends_with(|c: char| c.is_ascii_digit()) => format!("{n} were {awake}"),
        _ => part.to_owned(),
    };
    said.split(" · ").map(part).collect::<Vec<_>>().join(" · ")
}
