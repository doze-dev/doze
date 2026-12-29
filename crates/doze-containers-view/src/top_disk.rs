//! The live view's disk screen: what the engine holds, kind by kind, as bars; what a clean-up
//! would remove, on screen before the key that does it; and what the last one gave back. Images go on a yes; a
//! volume is data, so the word is typed ([`disk::VOLUMES_WORD`]), as `clean --volumes` asks.

use super::Key;
use crate::disk::{self, image_name, images_said, volumes_said};
use crate::format::bytes;
use crate::text::Line;
use doze_containers_proto::control::{
    DiskReclaimView, DiskView, ImageGone, VolumeGone, VolumeView,
};
use doze_display::Tone;

/// How many cells the widest bar takes.
pub const BAR: usize = 30;
/// The fewest cells a bar is drawn in.
const LEAST: usize = 8;
/// What stands beside a bar: the kind, the size and the note.
const BESIDE: usize = 42;
/// How many things a preview names before it counts the rest.
const NAMED: usize = 3;

/// One kind of what the engine holds, as a bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bar {
    /// `images`, `volumes`, `containers`, `build cache`, `logs`.
    pub kind: &'static str,
    /// Cells of the bar that are in use.
    pub used: usize,
    /// Cells after them that nothing uses: what a clean-up would give back.
    pub unused: usize,
    /// `9.8 GB`.
    pub size: String,
    /// `5.1 GB unused`, when a clean-up would give some of it back.
    pub note: String,
}

impl Bar {
    /// The row in a window `width` wide: the kind, the bar (at most [`BAR`] cells, fewer so that the words after it
    /// are whole), the size and the note.
    #[must_use]
    pub fn line(&self, width: usize) -> Line {
        let cells = width.saturating_sub(BESIDE).clamp(LEAST, BAR);
        // Anything held still shows as one cell.
        let scaled = |n: usize| (n * cells).div_ceil(BAR);
        let (used, unused) = (scaled(self.used), scaled(self.unused));
        let rest = cells.saturating_sub(used + unused);
        let l = Line::of(format!(" {:<13}", self.kind))
            .bright("█".repeat(used))
            .dim("░".repeat(unused))
            .text(format!("{}  {:<9}", " ".repeat(rest), self.size));
        if self.note.is_empty() {
            l
        } else {
            l.dim(self.note.clone())
        }
    }
}

/// The bars, largest first as the engine lists its kinds: images, volumes, containers, build cache, logs. Each is
/// drawn against the largest; `would` is the dry run of a clean-up with volumes, for what nothing uses. Those of
/// `volumes` that were not measured are not in the sum, which says so.
#[must_use]
pub fn bars(d: &DiskView, would: Option<&DiskReclaimView>, volumes: &[VolumeView]) -> Vec<Bar> {
    let unmeasured = volumes.iter().filter(|v| v.bytes == 0).count();
    let unused_images: u64 = would.map_or(0, |r| r.images.iter().map(|i| i.bytes).sum());
    let unused_volumes: u64 = would.map_or(0, |r| r.volumes.iter().map(|v| v.bytes).sum());
    let kinds = [
        ("images", d.images_bytes, unused_images),
        ("volumes", d.volumes_bytes, unused_volumes),
        ("containers", d.containers_bytes, 0),
        ("build cache", d.build_cache_bytes, 0),
        ("logs", d.logs_bytes, 0),
    ];
    let largest = kinds.iter().map(|k| k.1).max().unwrap_or(0).max(1);
    let cells = |b: u64| {
        let n = u128::from(b) * BAR as u128 / u128::from(largest);
        // Anything held at all shows as one cell, unless it is under a hundredth of the largest.
        let least = usize::from(u128::from(b) * 100 >= u128::from(largest));
        usize::try_from(n).unwrap_or(BAR).max(least).min(BAR)
    };
    kinds
        .into_iter()
        .map(|(kind, held, unused)| {
            let unused = unused.min(held);
            let all = cells(held);
            let free = cells(unused).min(all);
            let unknown = if kind == "volumes" { unmeasured } else { 0 };
            let mut note = Vec::new();
            if unused > 0 {
                note.push(format!("{} unused", bytes(unused)));
            }
            if unknown > 0 {
                note.push(format!("{unknown} not measured"));
            }
            Bar {
                kind,
                used: all - free,
                unused: if unused > 0 { free } else { 0 },
                size: match held {
                    0 if unknown > 0 => "-".to_owned(),
                    n => bytes(n),
                },
                note: note.join(" · "),
            }
        })
        .collect()
}

/// The names of what would go, the first few with their sizes and the rest counted, in `width` columns: as
/// many names as fit with the count after them (at least one, at most [`NAMED`]).
fn named(all: &[String], width: usize) -> Line {
    let line = |shown: usize| {
        let mut said: Vec<String> = all.iter().take(shown).cloned().collect();
        let more = all.len().saturating_sub(shown);
        if more > 0 {
            said.push(format!("{more} more"));
        }
        format!("   {}", said.join(" · "))
    };
    let most = all.len().min(NAMED);
    let fits = (1..=most)
        .rev()
        .map(line)
        .find(|l| l.chars().count() <= width);
    Line::new().dim(fits.unwrap_or_else(|| line(1)))
}

/// What a clean-up would remove, before the key that does it, in `width` columns. `would` is the engine's dry
/// run for what is asked (`volumes`: with volumes).
#[must_use]
pub fn preview(would: &DiskReclaimView, volumes: bool, width: usize) -> Vec<Line> {
    let takes_volumes = volumes && !would.volumes.is_empty();
    if would.images.is_empty() && !takes_volumes {
        return vec![Line::of(if volumes {
            " Clean would remove nothing: no image and no volume is unused."
        } else {
            " Clean would remove nothing: no image is unused. Volumes are kept."
        })];
    }
    let mut out = Vec::new();
    if !would.images.is_empty() {
        out.push(Line::of(format!(
            " Clean would remove {}.{}",
            images_said(would),
            if volumes { "" } else { " Volumes are kept." }
        )));
        let one = |i: &ImageGone| format!("{} {}", image_name(i), bytes(i.bytes));
        out.push(named(
            &would.images.iter().map(one).collect::<Vec<_>>(),
            width,
        ));
    }
    if takes_volumes {
        out.push(
            Line::of(format!(" Clean would remove {}. ", volumes_said(would)))
                .span(Tone::Warn, "A volume is data. This cannot be undone."),
        );
        let one = |v: &VolumeGone| match v.bytes {
            0 => format!("{} ({})", v.name, crate::volumes::UNKNOWN),
            n => format!("{} {}", v.name, bytes(n)),
        };
        out.push(named(
            &would.volumes.iter().map(one).collect::<Vec<_>>(),
            width,
        ));
    }
    out
}

/// The screen's keys. Cleaning is offered only when there is something to remove.
#[must_use]
pub fn legend(would: Option<&DiskReclaimView>, volumes: bool) -> Vec<Key> {
    let key = |key, does: &str| Key {
        key,
        does: does.to_owned(),
    };
    let mut keys = Vec::new();
    if would.is_some_and(|r| !r.images.is_empty() || (volumes && !r.volumes.is_empty())) {
        keys.push(key("c", "clean these"));
    }
    keys.push(key(
        "v",
        if volumes {
            "keep volumes"
        } else {
            "include volumes"
        },
    ));
    keys.extend([key(":", "go to"), key("esc", "back")]);
    keys
}

/// The question before images go: a yes is enough.
#[must_use]
pub fn yes_question() -> Line {
    Line::of(format!(" {}   ", disk::YES_QUESTION))
        .bright("y")
        .text(" remove    ")
        .bright("n")
        .text(" no")
}

/// The question before volumes go: their word, typed. `typed` is what has been typed so far; `wakes` says the
/// engine sleeps and is woken by the removal.
#[must_use]
pub fn typed_question(typed: &str, wakes: bool) -> Line {
    Line::of(" ")
        .text(if wakes { super::shelf_view::WAKES } else { "" })
        .text("Type the word ")
        .bright(disk::VOLUMES_WORD)
        .text(" to go on: ")
        .span(Tone::Warn, typed.to_owned())
        .bright("▏")
}

/// What the last clean-up did: `✓  removed 6 images · 5.1 GB back`, and what the engine held before and holds
/// now when both are known.
#[must_use]
pub fn cleaned(r: &DiskReclaimView, before: Option<u64>, now: Option<&DiskView>) -> Line {
    let l = Line::of(" ").then(disk::removed(r));
    match (before, now) {
        (Some(before), Some(now)) if !(r.images.is_empty() && r.volumes.is_empty()) => {
            l.dim(format!(
                " · {} before, {} now",
                bytes(before),
                bytes(disk::total(now))
            ))
        }
        _ => l,
    }
}
