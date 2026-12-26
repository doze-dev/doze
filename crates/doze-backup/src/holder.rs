//! Who is at work on the data that a note is about, for whoever finds a block barred by it. The lock beside the note says
//! which process holds it and what that does, and the system says whether it was stopped where it stands (Ctrl-Z): such a
//! one holds on to everything and does nothing, so a person has to hear how it goes on, and how it ends.

use crate::note::Note;
use std::path::Path;

/// What doze does once a restore was stopped halfway, in the words of everybody who says so.
pub const PUTTING_BACK: &str = "putting back what a stopped restore left";

/// What a holder does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Doing {
    /// It puts the new data in place.
    Replaces,
    /// It puts the old data back.
    PutsBack,
}

impl Doing {
    /// The text of a lock that this process holds.
    pub(crate) fn mine(self) -> String {
        let what = match self {
            Doing::Replaces => "restore",
            Doing::PutsBack => "undo",
        };
        format!("{} {what}\n", std::process::id())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Holder {
    /// `None`: its lock does not say (Windows shows a locked file to nobody).
    pid: Option<u32>,
    doing: Doing,
    stopped: bool,
}

/// Who holds the lock at `lock`; `None`: nobody does.
pub(crate) fn of(lock: &Path) -> Option<Holder> {
    if !matches!(doze_os::fs::held(lock), Ok(true)) {
        return None;
    }
    let text = std::fs::read_to_string(lock).unwrap_or_default();
    let mut words = text.split_ascii_whitespace();
    let pid = words.next().and_then(|w| w.parse().ok());
    let doing = match words.next() {
        Some("undo") => Doing::PutsBack,
        _ => Doing::Replaces,
    };
    Some(Holder {
        pid,
        doing,
        stopped: pid.is_some_and(doze_os::identity::stopped),
    })
}

impl Holder {
    /// One that cannot be looked at.
    pub(crate) const UNKNOWN: Holder = Holder {
        pid: None,
        doing: Doing::Replaces,
        stopped: false,
    };

    /// It puts the old data back, and gets on with it.
    pub(crate) fn puts_back(self) -> bool {
        self.doing == Doing::PutsBack && !self.stopped
    }

    /// What is so, and each way on. `named`: whose data it is said to be, else `its`.
    pub(crate) fn said(self, note: &Note, named: bool) -> String {
        let blocks = note.blocks().join(", ");
        let by = self.pid.map(|pid| format!(", pid {pid},"));
        let by = by.unwrap_or_default();
        let is = match (self.doing, named) {
            (Doing::Replaces, true) => {
                format!("the data of {blocks} is being replaced by a `doze restore`{by}")
            }
            (Doing::Replaces, false) => {
                format!("its data is being replaced by a `doze restore`{by}")
            }
            (Doing::PutsBack, true) => format!("doze{by} is {PUTTING_BACK} of {blocks}"),
            (Doing::PutsBack, false) => format!("doze{by} is {PUTTING_BACK}"),
        };
        let is = is.trim_end_matches(',');
        let Some(pid) = self.pid else {
            return format!("{is}: wait until that is done");
        };
        let after = match (self.doing, &note.kept) {
            (Doing::Replaces, Some(_)) => "ends it, and the old data is put back",
            (Doing::Replaces, None) => "ends it, and leaves the data half replaced",
            (Doing::PutsBack, _) => "ends it, and the next doze puts the old data back",
        };
        if self.stopped {
            let who = match self.doing {
                Doing::Replaces => "which",
                Doing::PutsBack => "and",
            };
            return format!(
                "{is}, {who} is stopped (Ctrl-Z): `fg` in its terminal continues it, or `kill -9 {pid}` {after}"
            );
        }
        format!("{is}: wait until that is done, or `kill -9 {pid}` {after}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One that is stopped (Ctrl-Z) does not get on with it: whoever waited for it would wait for ever.
    #[test]
    fn only_one_that_gets_on_with_it_is_waited_for() {
        let holder = |doing, stopped| Holder {
            pid: Some(7),
            doing,
            stopped,
        };
        assert!(holder(Doing::PutsBack, false).puts_back());
        assert!(!holder(Doing::PutsBack, true).puts_back());
        assert!(!holder(Doing::Replaces, false).puts_back());
        assert!(!Holder::UNKNOWN.puts_back());
    }
}
