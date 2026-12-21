//! The live view's other tables (storyboard tui-08, tui-09): images and volumes, each the Containers tab's own
//! lines ([`shelf`]) under its titles, the views `:` goes to, and the questions before something is removed. An
//! image goes on a yes; a volume is data, so its name is typed.

use super::Key;
use crate::format::ago;
use crate::shelf::{self, ImageLine, VolumeLine};
use crate::text::{Line, middle};
use doze_containers_proto::control::DiskReclaimView;
use doze_display::Tone;

/// A view `:` goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The table of containers: where the live view opens.
    Containers,
    /// Images.
    Images,
    /// Volumes.
    Volumes,
    /// What the engine holds on disk, and cleaning.
    Disk,
    /// The engine: `status`'s lines.
    Engine,
    /// The engine's settings, changed in place.
    Settings,
}

impl View {
    /// Every view, in the order the `:` line lists them.
    pub const ALL: [View; 6] = [
        View::Containers,
        View::Images,
        View::Volumes,
        View::Disk,
        View::Engine,
        View::Settings,
    ];

    /// Its name, as it is typed after `:`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            View::Containers => "containers",
            View::Images => "images",
            View::Volumes => "volumes",
            View::Disk => "disk",
            View::Engine => "engine",
            View::Settings => "settings",
        }
    }

    /// The view `typed` names: the first whose name begins with it. Nothing typed names none.
    #[must_use]
    pub fn typed(typed: &str) -> Option<View> {
        let want = typed.trim().to_lowercase();
        if want.is_empty() {
            return None;
        }
        View::ALL.into_iter().find(|v| v.name().starts_with(&want))
    }
}

/// The `:` line: what is typed, then every view, the one it names bright.
#[must_use]
pub fn go_to(typed: &str) -> Line {
    let named = View::typed(typed);
    let mut l = Line::of(" ")
        .bright(":")
        .span(Tone::Warn, typed.to_owned())
        .bright("▏")
        .text("    ");
    for (n, v) in View::ALL.into_iter().enumerate() {
        if n > 0 {
            l = l.dim(" · ");
        }
        l = if named == Some(v) {
            l.bright(v.name())
        } else {
            l.dim(v.name())
        };
    }
    l
}

/// A table of the shelf: its titles and its rows, cell by cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// The titles, in capitals as the containers' are.
    pub titles: Vec<String>,
    /// Each row's cells, under the titles.
    pub rows: Vec<Vec<Line>>,
}

impl Table {
    /// How wide each column is, with the gap after it.
    #[must_use]
    pub fn widths(&self) -> Vec<usize> {
        self.titles
            .iter()
            .enumerate()
            .map(|(n, title)| {
                let widest = self
                    .rows
                    .iter()
                    .filter_map(|r| r.get(n))
                    .map(Line::width)
                    .max()
                    .unwrap_or(0);
                widest.max(title.chars().count()) + 3
            })
            .collect()
    }

    /// The table in `room` columns, its margin of three left out: the names and who uses them are cut first, then
    /// the columns that matter least go, so that no name pushes the others off the screen.
    #[must_use]
    pub fn fitted(&self, room: usize) -> Table {
        let mut t = self.clone();
        // The margin before it, and a column free after it.
        let room = room.saturating_sub(4);
        t.shrink(room, ROOMY, false);
        // Who uses them gives up more before any column goes: it ends in an ellipsis and loses little.
        t.shrink(room, ENDS, true);
        for title in DROPPED {
            if t.across() <= room {
                break;
            }
            t.drop_column(title);
        }
        t.shrink(room, NARROW, false);
        t
    }

    fn across(&self) -> usize {
        self.widths().iter().sum::<usize>().saturating_sub(GAP)
    }

    fn drop_column(&mut self, title: &str) {
        let Some(at) = self.titles.iter().position(|t| t == title) else {
            return;
        };
        self.titles.remove(at);
        for row in &mut self.rows {
            if at < row.len() {
                row.remove(at);
            }
        }
    }

    /// Cuts the first and the last column (the last alone with `last_only`), the wider one first, down to `least`
    /// columns, until the table fits.
    fn shrink(&mut self, room: usize, least: usize, last_only: bool) {
        loop {
            let over = self.across().saturating_sub(room);
            let widths = self.widths();
            let last = widths.len().saturating_sub(1);
            let ends = [0, last];
            let widest = ends
                .into_iter()
                .filter(|n| !last_only || *n == last)
                .filter_map(|n| widths.get(n).map(|w| (w.saturating_sub(GAP), n)))
                .filter(|(w, _)| *w > least)
                .max();
            let Some((width, at)) = widest.filter(|_| over > 0) else {
                return;
            };
            let to = width.saturating_sub(over).max(least);
            for row in &mut self.rows {
                if let Some(cell) = row.get_mut(at) {
                    // A name keeps both its ends; a list of who uses it keeps its start.
                    *cell = if at == 0 {
                        narrowed(cell, to)
                    } else {
                        cell.clone().cut(to)
                    };
                }
            }
        }
    }
}

/// Between two columns.
const GAP: usize = 3;
/// How far a name is cut while there is another column to give up, and how far after.
const ROOMY: usize = 28;
const NARROW: usize = 12;
/// How far who uses them is cut before a column goes.
const ENDS: usize = 16;
/// The columns that go in a narrow window, first to last.
const DROPPED: [&str; 3] = ["SHARED", "PULLED", "BUILT FOR"];

/// A cell in `width` columns: one run of words keeps both its ends, several are cut at the end.
fn narrowed(cell: &Line, width: usize) -> Line {
    match cell.0.as_slice() {
        _ if cell.width() <= width => cell.clone(),
        [one] => Line::new().span(one.tone, middle(&one.text, width)),
        _ => cell.clone().cut(width),
    }
}

fn titles(header: &[&str]) -> Vec<String> {
    header.iter().map(|t| t.to_uppercase()).collect()
}

fn used_by(names: &[String]) -> Line {
    if names.is_empty() {
        Line::new().dim(shelf::NOTHING)
    } else {
        Line::of(names.join(", "))
    }
}

/// The images' table. An image built for another machine is marked: it runs translated, and slower.
#[must_use]
pub fn images(lines: &[ImageLine]) -> Table {
    Table {
        titles: titles(&shelf::IMAGE_HEADER),
        rows: lines
            .iter()
            .map(|i| {
                let built = if i.translated { Tone::Warn } else { Tone::Text };
                vec![
                    Line::of(crate::stock::short(&i.name).to_owned()),
                    Line::new().span(built, i.built_for.clone()),
                    Line::of(i.own.clone()),
                    Line::of(i.shared.clone()),
                    Line::of(i.pulled.clone()),
                    used_by(&i.used_by),
                ]
            })
            .collect(),
    }
}

/// The volumes' table. One that nothing mounts says when it was last used, when the engine's dry run of a
/// clean-up with volumes (`would`) knows.
#[must_use]
pub fn volumes(lines: &[VolumeLine], would: Option<&DiskReclaimView>, now_ms: u64) -> Table {
    let last_used = |name: &str| {
        would?
            .volumes
            .iter()
            .find(|v| v.name == name)?
            .last_used_ms
            .map(|at| format!(" · last used {}", ago(now_ms.saturating_sub(at))))
    };
    Table {
        titles: titles(&shelf::VOLUME_HEADER),
        rows: lines
            .iter()
            .map(|v| {
                let by = used_by(&v.used_by);
                vec![
                    Line::of(v.name.clone()),
                    Line::of(v.size.clone()),
                    match last_used(&v.full).filter(|_| v.used_by.is_empty()) {
                        Some(when) => by.dim(when),
                        None => by,
                    },
                ]
            })
            .collect(),
    }
}

/// `14 images · 9.8 GB · 5.1 GB used by nothing`: the summary of [`shelf::images_summary`] with its noun.
#[must_use]
pub fn counted(summary: &str, one: &str, many: &str) -> String {
    match summary.split_once(" · ") {
        Some(("1", rest)) => format!("1 {one} · {rest}"),
        Some((n, rest)) => format!("{n} {many} · {rest}"),
        None => summary.to_owned(),
    }
}

/// The keys under a table of the shelf.
#[must_use]
pub fn legend(has_rows: bool) -> Vec<Key> {
    let key = |key, does: &str| Key {
        key,
        does: does.to_owned(),
    };
    let mut keys = Vec::new();
    if has_rows {
        keys.push(key("⌫", "remove"));
    }
    keys.extend([key("/", "filter"), key(":", "go to"), key("esc", "back")]);
    keys
}

/// The keys of a screen with nothing to move in.
#[must_use]
pub fn plain_legend() -> Vec<Key> {
    legend(false).into_iter().filter(|k| k.key != "/").collect()
}

/// The question before an image goes: `Remove postgres:16?` and its two keys.
#[must_use]
pub fn remove_image(name: &str) -> Line {
    Line::of(format!(" Remove {name}?   "))
        .bright("y")
        .text(" remove    ")
        .bright("n")
        .text(" no")
}

/// What is said before a removal that needs the VM while the engine sleeps: nothing wakes without a word.
pub const WAKES: &str = "The engine wakes to do it. ";

/// The question before a volume goes: its name, typed. `typed` is what has been typed so far; `wakes` says the
/// engine sleeps and is woken by the removal.
#[must_use]
pub fn remove_volume(name: &str, typed: &str, wakes: bool) -> Line {
    Line::of(" A volume is data. This cannot be undone. ")
        .text(if wakes { WAKES } else { "" })
        .text("Type ")
        .bright(name.to_owned())
        .text(" to remove it: ")
        .span(Tone::Warn, typed.to_owned())
        .bright("▏")
}

/// A volume that containers mount is not asked about: the engine would refuse, so it is said at once, naming
/// them as the table does.
#[must_use]
pub fn volume_in_use(name: &str, by: &[String]) -> String {
    in_use(name, "mounted", by)
}

/// An image that containers were made from is not asked about either: the engine would refuse (Docker's words,
/// `conflict: unable to remove repository reference … (must force)`), so it is said at once in ours.
#[must_use]
pub fn image_in_use(name: &str, by: &[String]) -> String {
    in_use(name, "used", by)
}

/// What is said when the engine refuses to remove an image a container uses that the table did not know of (one
/// made a moment ago): the engine's own words name the container by id, cut off at the screen's edge.
#[must_use]
pub fn image_in_use_unknown(name: &str) -> String {
    format!("{name} is used by a container: remove it first")
}

fn in_use(name: &str, how: &str, by: &[String]) -> String {
    format!(
        "{name} is {how} by {}: remove {} first",
        by.join(", "),
        if by.len() == 1 { "it" } else { "them" }
    )
}

/// What is said once something of the shelf is gone.
#[must_use]
pub fn removed(name: &str) -> String {
    format!("removed {name}")
}
