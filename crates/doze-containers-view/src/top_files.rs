//! A container's files in the live view: the pane beside its facts, environment and inspect. It says what the
//! app's Files tab says ([`crate::files`]) where a terminal can say the same, and its own where it differs: a
//! copy is saved to the folder the program was started in, with a key.
//!
//! The pane only reads: it lists, previews and saves a copy to this machine. Nothing in the container is written,
//! moved or removed, and looking never wakes anything.

use super::Key;
use crate::files::{self, NoText, PREVIEW_MOST};
use crate::format::bytes;
use crate::logs::thousands;
use crate::text::Line;
use doze_containers_proto::files::{DirEntry, DirListing, EntryKind};
use doze_display::Tone;

/// The pane's name, in its frame.
pub const TITLE: &str = "Files";

/// While the engine is asked.
pub const READING: &str = "reading…";

/// The table's titles.
pub const TITLES: [&str; 3] = ["NAME", "SIZE", "MODIFIED"];

/// An entry's name as the table says it: a folder ends in `/`, a link says where it leads.
#[must_use]
pub fn name(e: &DirEntry) -> String {
    match (e.kind, files::link(e)) {
        (EntryKind::Dir, _) => format!("{}/", e.name),
        (_, Some(to)) => format!("{} {to}", e.name),
        _ => e.name.clone(),
    }
}

/// The tone of an entry's name: what opens as a folder stands out, what cannot be read is quiet.
#[must_use]
pub fn tone(e: &DirEntry) -> Tone {
    if e.opens() {
        Tone::Bright
    } else if previews(e) {
        Tone::Text
    } else {
        Tone::Dim
    }
}

/// Whether ⏎ on `e` reads a file: a regular file, or a link that leads to one.
#[must_use]
pub fn previews(e: &DirEntry) -> bool {
    e.kind == EntryKind::File || e.leads_to == Some(EntryKind::File)
}

/// Under the last row of a folder the engine cut short: how many it shows and how many it does not.
#[must_use]
pub fn more(l: &DirListing) -> Option<String> {
    let shown = l.entries.len();
    let total = usize::try_from(l.total).unwrap_or(usize::MAX);
    files::more(l).map(|said| {
        format!(
            "{said} · {} not shown",
            thousands(total.saturating_sub(shown))
        )
    })
}

/// What stands in place of a file's text: its name and size, why there is no text, and how to get a copy when one
/// is worth having.
#[must_use]
pub fn no_text(why: NoText, name: &str, size: u64) -> Vec<Line> {
    let mut out = vec![
        Line::new().bright(name).dim(format!(" · {}", bytes(size))),
        Line::new(),
        Line::of(why.why(u64::from(PREVIEW_MOST))),
    ];
    if why.worth_saving() {
        out.push(
            Line::new()
                .bright("s")
                .text(" saves a copy to the folder this was started in."),
        );
    }
    out
}

/// What a save did: where the copy is, and that it took another name when its own was taken (nothing is ever
/// written over).
#[must_use]
pub fn saved(wanted: &str, name: &str, dir: &str, size: u64) -> String {
    if wanted == name {
        format!("saved {name} to {dir} · {}", bytes(size))
    } else {
        // The new name first: a narrow window cuts the end of the line, never where the copy is.
        format!(
            "saved as {name} in {dir} · {} · {wanted} is there already and was not written over",
            bytes(size)
        )
    }
}

/// `s` on something that is not a file.
#[must_use]
pub fn not_saved(e: &DirEntry) -> String {
    if e.opens() {
        format!(
            "{} is a folder: ⏎ opens it, and only a file is saved",
            e.name
        )
    } else {
        format!(
            "{} is not a regular file, so there is nothing to save",
            e.name
        )
    }
}

/// A folder or a file the engine would not give: what was asked, then the engine's own words.
#[must_use]
pub fn refused(path: &str, why: &str) -> (String, String) {
    (format!("{path} could not be read."), why.to_owned())
}

/// The engine was built before it could list files: what the app says, with the key that asks again here.
#[must_use]
pub fn too_old(inv: crate::Invocation) -> (String, String) {
    let (what, _) = files::too_old(inv);
    let fix = format!("Update it with {}, then press r.", inv.cmd("install"));
    (what, fix)
}

/// ⌫ at the root.
pub const AT_ROOT: &str = "this is the top folder of the container";

/// A save that is on its way.
#[must_use]
pub fn saving(name: &str) -> String {
    format!("saving {name}…")
}

/// What the pane shows, for its keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Showing {
    /// A folder's entries, the selected one given.
    Folder {
        /// ⏎ on the selected entry opens a folder (`Some(true)`), reads a file (`Some(false)`); `None`: nothing
        /// is selected, or it is neither.
        opens: Option<bool>,
        /// It is the top folder.
        root: bool,
    },
    /// A file: its text, or why there is none.
    File {
        /// A copy can be saved.
        saves: bool,
    },
    /// The engine would not list or read; `asleep` when that was because its VM sleeps.
    Refused {
        /// The VM sleeps: the wake is offered.
        asleep: bool,
    },
}

/// The pane's keys.
#[must_use]
pub fn legend(showing: Showing) -> Vec<Key> {
    let key = |key, does: &str| Key {
        key,
        does: does.to_owned(),
    };
    match showing {
        Showing::Folder { opens, root } => {
            let mut keys = Vec::new();
            match opens {
                Some(true) => keys.push(key("⏎", "open folder")),
                Some(false) => {
                    keys.push(key("⏎", "preview"));
                    keys.push(key("s", "save a copy"));
                }
                None => {}
            }
            if !root {
                keys.push(key("⌫", "up"));
            }
            keys.push(key("r", "read again"));
            keys.push(key("esc", "facts"));
            keys
        }
        Showing::File { saves } => {
            let mut keys = Vec::new();
            if saves {
                keys.push(key("s", "save a copy"));
            }
            keys.push(key("g G", "top bottom"));
            keys.push(key("esc", "files"));
            keys
        }
        Showing::Refused { asleep } => {
            let mut keys = Vec::new();
            if asleep {
                keys.push(key("w", "wake the engine"));
            }
            keys.push(key("r", "try again"));
            keys.push(key("esc", "facts"));
            keys
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn entry(name: &str, kind: EntryKind) -> DirEntry {
        DirEntry {
            name: name.into(),
            kind,
            size: 0,
            mode: 0o644,
            mtime_secs: 0,
            link: None,
            leads_to: None,
        }
    }

    #[test]
    fn a_folder_cut_short_says_how_many_are_not_shown() {
        let mut l = DirListing {
            path: "/var/cache".into(),
            entries: vec![entry("a", EntryKind::File), entry("b", EntryKind::File)],
            total: 2,
        };
        assert_eq!(more(&l), None);
        l.total = 5002;
        assert_eq!(
            more(&l).unwrap(),
            "showing the first 2 of 5002 entries · 5,000 not shown"
        );
    }

    #[test]
    fn a_name_says_what_it_is_and_a_save_never_hides_a_new_name() {
        let mut link = entry("sh", EntryKind::Link);
        link.link = Some("busybox".into());
        link.leads_to = Some(EntryKind::File);
        assert_eq!(name(&entry("etc", EntryKind::Dir)), "etc/");
        assert_eq!(name(&link), "sh → busybox");
        assert!(previews(&link) && !previews(&entry("null", EntryKind::Other)));
        assert_eq!(
            saved("hosts", "hosts", "~/code", 1536),
            "saved hosts to ~/code · 1.5 KB"
        );
        let renamed = saved("hosts", "hosts (2)", "~/code", 1536);
        assert_eq!(
            renamed,
            "saved as hosts (2) in ~/code · 1.5 KB · hosts is there already and was not written over"
        );
        assert!(not_saved(&entry("etc", EntryKind::Dir)).contains("folder"));
    }

    #[test]
    fn the_wake_is_a_key_only_while_the_engine_sleeps() {
        let keys = |s| {
            legend(s)
                .iter()
                .map(|k| k.key)
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(keys(Showing::Refused { asleep: true }), "w r esc");
        assert_eq!(keys(Showing::Refused { asleep: false }), "r esc");
        let folder = Showing::Folder {
            opens: Some(false),
            root: true,
        };
        assert_eq!(keys(folder), "⏎ s r esc");
        assert_eq!(keys(Showing::File { saves: false }), "g G esc");
        let binary = no_text(NoText::Binary, "app", 2048);
        assert_eq!(binary.len(), 4);
        assert_eq!(no_text(NoText::Empty, "empty", 0).len(), 3);
    }
}
