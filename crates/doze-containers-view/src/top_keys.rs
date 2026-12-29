//! The sheet of keys (`?`): the keys of the screen it was opened on, then the ones every screen has. Which keys
//! those are is said here once, whatever the window; how they stand in it is worked out from their words, so no
//! column runs into the next.

use super::Key;
use crate::invocation::Invocation;
use crate::text::Line;

/// What was on screen when the sheet was opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The table of containers.
    Containers,
    /// One container's details.
    Details,
    /// Its environment, or the whole of it as JSON.
    Text,
    /// Its files.
    Files,
    /// One of its files, being read.
    Preview,
    /// A log.
    Log,
    /// The engine's own log.
    EngineLog,
    /// The logs of a group's containers in one.
    GroupLog,
    /// The images.
    Images,
    /// The volumes.
    Volumes,
    /// The disk, with what a clean-up would remove.
    Disk,
    /// The engine.
    Engine,
    /// The settings.
    Settings,
    /// The services of a Compose project or a doze stack.
    Services,
    /// The file they were made from.
    StackFile,
}

/// Keys and what each does.
type Keys = &'static [(&'static str, &'static str)];

const MOVES: Keys = &[("↑ ↓ j k", "move"), ("g G", "first, last")];
const SCROLLS: Keys = &[("↑ ↓ j k", "scroll"), ("g G", "top, bottom")];

const CONTAINERS: Keys = &[
    ("⏎", "open, wake, start"),
    ("l", "logs"),
    ("s", "shell"),
    ("d", "details"),
    ("z", "sleep it"),
    ("x", "stop"),
    ("R", "restart"),
    ("⌫", "remove a stopped one"),
    ("X", "clear all stopped"),
    ("c", "copy its address"),
    ("C", "copy how to connect"),
    ("/", "filter"),
    ("1…8", "sort by a column"),
    ("p", "a pull's layers"),
    ("⏎", "on a group: open it"),
];
const DETAILS: Keys = &[
    ("e", "environment"),
    ("i", "inspect, as JSON"),
    ("f", "files"),
    ("l", "logs"),
    ("s", "shell"),
    ("z", "sleep it"),
    ("x", "stop"),
    ("R", "restart"),
    ("⌫", "remove a stopped one"),
    ("c", "copy its address"),
    ("C", "copy how to connect"),
    ("[ ]", "other containers"),
];
const TEXT: Keys = &[
    ("v", "show, hide secrets"),
    ("e", "environment"),
    ("i", "inspect, as JSON"),
    ("[ ]", "other containers"),
];
const FILES: Keys = &[
    ("⏎", "open, preview"),
    ("⌫", "the folder above"),
    ("s", "save a copy"),
    ("r", "read again"),
    ("[ ]", "other containers"),
];
const PREVIEW: Keys = &[("s", "save a copy"), ("r", "read again")];
const LOG: Keys = &[
    ("f", "follow on, off"),
    ("/", "search"),
    ("n N", "match before, after"),
    ("w", "wrap long lines"),
    ("s", "save to a file"),
    ("[ ]", "other containers"),
];
/// A log that is no one container's.
const SHARED_LOG: Keys = &[
    ("f", "follow on, off"),
    ("/", "search"),
    ("n N", "match before, after"),
    ("w", "wrap long lines"),
    ("s", "save to a file"),
];
const SHELF: Keys = &[("⏎", "its container"), ("⌫", "remove"), ("/", "filter")];
const DISK: Keys = &[("c", "clean what is listed"), ("v", "with volumes too")];
const ENGINE: Keys = &[("[ ]", "warm time")];
const SETTINGS: Keys = &[("[ ]", "less, more"), ("⏎ e", "type a value")];
const SERVICES: Keys = &[
    ("⏎", "details of one"),
    ("a", "start, or wake all"),
    ("z", "sleep all"),
    ("x", "stop all"),
    ("f", "their file"),
    ("l", "their logs together"),
];
const STACK_FILE: Keys = &[("f", "next file"), ("l", "their logs together")];

/// The keys every screen has.
const ANYWHERE: Keys = &[
    ("^k", super::search::DOES),
    (":", "go to a view"),
    ("Z", "sleep the engine"),
    ("w", "wake it"),
    ("L", "the engine's log"),
    ("r", "try again"),
    ("esc", "back"),
    ("q", "back, or quit"),
    ("^c", "quit"),
];
/// Those that a log leaves: its own keys take the letters.
const IN_A_LOG: Keys = &[
    ("^k", super::search::DOES),
    ("esc", "back"),
    ("q", "back"),
    ("^c", "quit"),
];

impl Place {
    /// What its keys stand under, those that move in it, and its own.
    fn own(self) -> (&'static str, Keys, Keys) {
        match self {
            Place::Containers => ("Containers", MOVES, CONTAINERS),
            Place::Details => ("Details", SCROLLS, DETAILS),
            Place::Text => ("Environment and inspect", SCROLLS, TEXT),
            Place::Files => ("Files", MOVES, FILES),
            Place::Preview => ("A file", SCROLLS, PREVIEW),
            Place::Log => ("A log", SCROLLS, LOG),
            Place::EngineLog => ("The engine's log", SCROLLS, SHARED_LOG),
            Place::GroupLog => ("Their logs together", SCROLLS, SHARED_LOG),
            Place::Images => ("Images", MOVES, SHELF),
            Place::Volumes => ("Volumes", MOVES, SHELF),
            Place::Disk => ("Disk", &[], DISK),
            Place::Engine => ("Engine", &[], ENGINE),
            Place::Settings => ("Settings", MOVES, SETTINGS),
            Place::Services => ("Services", MOVES, SERVICES),
            Place::StackFile => ("Their file", SCROLLS, STACK_FILE),
        }
    }
}

/// The most keys on a row: more would be read across where the eye goes down.
const ACROSS: usize = 3;
/// The columns between two keys.
const GAP: usize = 3;

/// The keys of `sections` in rows of a window `width` wide, every column as wide as the longest of all of them.
fn rows(sections: &[(&str, Vec<(&str, &str)>)], width: usize) -> Vec<Line> {
    let all = || sections.iter().flat_map(|(_, keys)| keys);
    let widest = |of: fn(&(&str, &str)) -> usize| all().map(of).max().unwrap_or(0);
    let key = widest(|(k, _)| k.chars().count()) + 2;
    let does = widest(|(_, d)| d.chars().count()) + GAP;
    let across = ((width + GAP).saturating_sub(2) / (key + does)).clamp(1, ACROSS);
    let mut out = Vec::new();
    for (title, keys) in sections {
        if !out.is_empty() {
            out.push(Line::new());
        }
        out.push(Line::of(" ").bright((*title).to_owned()));
        // Down the first column, then the next: the order they are listed in is the order they are read in.
        let tall = keys.len().div_ceil(across);
        for n in 0..tall {
            let mut l = Line::of("  ");
            for (k, d) in keys.iter().skip(n).step_by(tall) {
                l = l.bright(format!("{k:<key$}")).text(format!("{d:<does$}"));
            }
            out.push(l.trim_end());
        }
    }
    out
}

/// The sheet for `place`, in a window `width` wide: its own keys, the ones every screen has, and that looking wakes
/// nothing.
#[must_use]
pub fn sheet(place: Place, inv: &Invocation, width: usize) -> Vec<Line> {
    let (title, moves, own) = place.own();
    let anywhere = match place {
        Place::Log | Place::EngineLog => IN_A_LOG,
        _ => ANYWHERE,
    };
    let sections = [
        (title, [moves, own].concat()),
        ("Everywhere", anywhere.to_vec()),
    ];
    let mut out = rows(&sections, width);
    out.push(Line::new());
    let more = format!("Looking wakes nothing. In a pipe: {}", inv.cmd("status -w"));
    let said = Line::new().dim(more).wrap(width.saturating_sub(2).max(1));
    out.extend(said.into_iter().map(|l| Line::of(" ").then(l)));
    out
}

/// The keys under the sheet; `scrolls` when the window does not hold all of it.
#[must_use]
pub fn legend(scrolls: bool) -> Vec<Key> {
    let key = |key, does: &str| Key {
        key,
        does: does.to_owned(),
    };
    let mut keys = Vec::new();
    if scrolls {
        keys.push(key("j k", "scroll"));
    }
    keys.push(key("esc", "back"));
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACES: [Place; 15] = [
        Place::Containers,
        Place::Details,
        Place::Text,
        Place::Files,
        Place::Preview,
        Place::Log,
        Place::EngineLog,
        Place::GroupLog,
        Place::Images,
        Place::Volumes,
        Place::Disk,
        Place::Engine,
        Place::Settings,
        Place::Services,
        Place::StackFile,
    ];

    /// Every key's words are whole in every window, nothing is wider than it, and two keys never touch.
    #[test]
    fn no_column_runs_into_the_next_in_any_window() {
        for place in PLACES {
            let (_, moves, own) = place.own();
            for width in [40, 60, 80, 100, 120, 200] {
                let lines = sheet(place, &Invocation::DZC, width);
                for l in &lines {
                    assert!(l.width() <= width, "{width}: {}", l.plain());
                }
                let all: Vec<String> = lines.iter().map(|l| format!("{}   ", l.plain())).collect();
                for (key, does) in moves.iter().chain(own) {
                    let whole = |l: &String| {
                        l.split_once(&format!(" {key} "))
                            .is_some_and(|(_, rest)| rest.contains(&format!("{does}   ")))
                    };
                    let said = format!("{place:?} {width}: {key} {does}\n{}", all.join("\n"));
                    assert!(all.iter().any(whole), "{said}");
                }
            }
        }
    }

    #[test]
    fn each_screen_leads_with_its_own_keys() {
        let first = |p| sheet(p, &Invocation::DZC, 80)[0].plain();
        assert_eq!(first(Place::Log), " A log");
        assert_eq!(first(Place::Images), " Images");
        let log = sheet(Place::Log, &Invocation::DZC, 80);
        let log: String = log.iter().map(|l| l.plain() + "\n").collect();
        assert!(log.contains("match before, after") && !log.contains("sort by"));
    }
}
