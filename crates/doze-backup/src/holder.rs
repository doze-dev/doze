//! Who is at work on the data that a note is about, for whoever finds a block barred by it. The lock beside the note says
//! which process holds it and what that does, and the system says whether it was stopped where it stands (Ctrl-Z): such a
//! one holds on to everything and does nothing, so a person has to hear how it goes on, and how it ends.

use crate::note::Note;
use std::path::Path;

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

    /// What is so, and each way on. `named`: whose data it is said to be, else `its`.
    pub(crate) fn said(self, note: &Note, named: bool) -> String {
        let old = match self.doing {
            Doing::Replaces => "",
            Doing::PutsBack => "old ",
        };
        let whose = match named {
            true => format!("the {old}data of {}", note.blocks().join(", ")),
            false => format!("its {old}data"),
        };
        let (does, who) = match self.doing {
            Doing::Replaces => ("being replaced", "a `doze restore`"),
            Doing::PutsBack => ("being put back", "doze"),
        };
        let Some(pid) = self.pid else {
            return format!("{whose} is {does} by {who} right now: wait until that is done");
        };
        let after = match (self.doing, &note.kept) {
            (Doing::Replaces, Some(_)) => "ends it, and the old data is put back",
            (Doing::Replaces, None) => "ends it, and leaves the data half replaced",
            (Doing::PutsBack, _) => "ends it, and the next doze puts the old data back",
        };
        if self.stopped {
            return format!(
                "{whose} is {does} by {who}, pid {pid}, which is stopped (Ctrl-Z): `fg` in its terminal continues it, or `kill -9 {pid}` {after}"
            );
        }
        format!(
            "{whose} is {does} by {who}, pid {pid}, right now: wait until that is done, or `kill -9 {pid}` {after}"
        )
    }
}
