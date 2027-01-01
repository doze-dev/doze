//! What the engine holds on disk (`disk`), and giving it back (`clean`): the preview, the question, the result.
//! Images go on a yes; a volume is data, so it needs its word typed.

use crate::format::{ago, bytes, count};
use crate::invocation::Invocation;
use crate::left_volumes::{self, Origins};
use crate::problem::{Problem, codes};
use crate::text::{Line, Mark};
use doze_containers_proto::control::{DiskReclaimView, DiskView, ImageGone};
use doze_order::Order;

/// The word typed before volumes are removed.
pub const VOLUMES_WORD: &str = "volumes";
/// The answer when the word typed was not it, and the last line of a dry run.
pub const NOTHING_REMOVED: &str = "nothing removed";
/// The question before images go (a yes is enough).
pub const YES_QUESTION: &str = "Remove them?";
/// How many items a preview names before it says how many more there are.
const SHOWN: usize = 2;

/// Everything the engine holds, in bytes.
#[must_use]
pub fn total(d: &DiskView) -> u64 {
    d.images_bytes + d.containers_bytes + d.volumes_bytes + d.build_cache_bytes + d.logs_bytes
}

/// `14 GB in use · 5.7 GB reclaimable`.
#[must_use]
pub fn summary(d: &DiskView) -> String {
    format!(
        "{} in use · {} reclaimable",
        bytes(total(d)),
        bytes(d.reclaimable_bytes)
    )
}

/// What `disk` knows beside the totals, from the lists the engine keeps (none of them wakes it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    /// Images in the store.
    pub images: Option<usize>,
    /// Bytes of the images no container uses.
    pub unused_image_bytes: Option<u64>,
    /// Volumes.
    pub volumes: Option<usize>,
    /// Volumes no container mounts.
    pub unused_volumes: Option<usize>,
}

/// `disk`'s lines: each kind with its size and what is known of it, then the total.
#[must_use]
pub fn lines(d: &DiskView, c: &Counts) -> Vec<Line> {
    let images = c.images.map(|n| {
        let mut s = count(n, "image", "images");
        if let Some(b) = c.unused_image_bytes.filter(|b| *b > 0) {
            s.push_str(&format!(" · {} not used by any container", bytes(b)));
        }
        s
    });
    let volumes = c.volumes.map(|n| {
        let mut s = count(n, "volume", "volumes");
        if let Some(u) = c.unused_volumes.filter(|u| *u > 0) {
            s.push_str(&format!(" · {u} not used by any container"));
        }
        s
    });
    let rows = [
        ("images", d.images_bytes, images),
        ("containers", d.containers_bytes, None),
        ("volumes", d.volumes_bytes, volumes),
        ("build cache", d.build_cache_bytes, None),
        ("logs", d.logs_bytes, None),
    ];
    let width = rows
        .iter()
        .map(|(_, b, _)| bytes(*b).len())
        .max()
        .unwrap_or(0);
    let mut out: Vec<Line> = rows
        .into_iter()
        .map(|(kind, b, note)| {
            let size = bytes(b);
            match note {
                Some(n) => Line::of(format!("{kind:<13}{size:<width$}")).dim(format!("   {n}")),
                None => Line::of(format!("{kind:<13}{size}")),
            }
        })
        .collect();
    out.push(Line::of(format!("{:<13}{}", "total", summary(d))));
    out
}

/// An image's name in a preview: its references, or its digest cut short.
#[must_use]
pub fn image_name(i: &ImageGone) -> String {
    if i.references.is_empty() {
        let digest = i.digest.to_string();
        format!("{} (untagged)", digest.chars().take(19).collect::<String>())
    } else {
        i.references.join(", ")
    }
}

fn image_bytes(r: &DiskReclaimView) -> u64 {
    r.images.iter().map(|i| i.bytes).sum()
}

pub(crate) fn images_said(r: &DiskReclaimView) -> String {
    format!(
        "{}, {}",
        count(r.images.len(), "image", "images"),
        bytes(image_bytes(r))
    )
}

pub(crate) fn volumes_said(r: &DiskReclaimView) -> String {
    format!(
        "{}, {}",
        count(r.volumes.len(), "volume", "volumes"),
        crate::volumes::held(r.volumes.iter().map(|v| v.bytes))
    )
}

/// The first images by name and size, largest first, the rest counted. One that gives nothing back says why: its layers
/// are another image's too, and stay with it.
fn image_rows(r: &DiskReclaimView) -> Vec<Line> {
    let mut images: Vec<&ImageGone> = r.images.iter().collect();
    images.order_by_key(|i| std::cmp::Reverse(i.bytes));
    let names: Vec<String> = images.iter().map(|i| image_name(i)).collect();
    let width = names.iter().map(|n| n.chars().count()).max().unwrap_or(0) + 3;
    let more = images.len().saturating_sub(SHOWN);
    let last = SHOWN.min(images.len()).saturating_sub(1);
    images
        .iter()
        .zip(&names)
        .take(SHOWN)
        .enumerate()
        .map(|(n, (i, name))| {
            let l = Line::of(format!("  {name:<width$}{}", bytes(i.bytes)));
            let l = if i.bytes == 0 {
                l.dim("   its layers are other images' too")
            } else {
                l
            };
            if n == last && more > 0 {
                l.dim(format!("   … {more} more: -o json lists all"))
            } else {
                l
            }
        })
        .collect()
}

/// A volume's name in a preview: one that the engine made up (64 digits of hex) is cut short.
fn volume_name(name: &str) -> String {
    match unnamed(name) {
        true => left_volumes::short(name),
        false => name.to_owned(),
    }
}

/// Whether the engine made `name` up. A clean-up's answer does not say which volumes nobody named.
fn unnamed(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Each volume with its size, when it was last used and, of one with no name of its own, whose it was.
fn volume_rows(r: &DiskReclaimView, now_ms: u64, origins: &Origins) -> Vec<Line> {
    let width = r
        .volumes
        .iter()
        .map(|v| volume_name(&v.name).chars().count())
        .max()
        .unwrap_or(0)
        + 3;
    r.volumes
        .iter()
        .map(|v| {
            let (name, held) = (volume_name(&v.name), crate::volumes::held([v.bytes]));
            let l = Line::of(format!("  {name:<width$}{held}"));
            let l = match v.last_used_ms {
                Some(at) => l.dim(format!("   last used {}", ago(now_ms.saturating_sub(at)))),
                None => l,
            };
            match unnamed(&v.name) {
                true => l.dim(format!("   {}", left_volumes::from(origins.get(&v.name)))),
                false => l,
            }
        })
        .collect()
}

/// A clean-up as the engine would do it: its dry run, for what the person asked.
#[derive(Debug, Clone, Copy)]
pub struct Plan<'a> {
    /// The engine's answer.
    pub r: &'a DiskReclaimView,
    /// `--volumes` was given.
    pub volumes: bool,
    /// Without `--volumes`: how many volumes no container mounts, when that was asked.
    pub unused_volumes: Option<usize>,
    /// Now, in milliseconds since the epoch.
    pub now_ms: u64,
    /// Whose the unnamed volumes were, as far as it is known.
    pub origins: &'a Origins,
}

impl Plan<'_> {
    /// Whether nothing would go.
    #[must_use]
    pub fn nothing(&self) -> bool {
        self.r.images.is_empty() && (!self.volumes || self.r.volumes.is_empty())
    }

    /// Whether volumes would go.
    #[must_use]
    pub fn takes_volumes(&self) -> bool {
        self.volumes && !self.r.volumes.is_empty()
    }

    /// `clean --dry-run`: what would go, what stays, and that nothing went.
    #[must_use]
    pub fn preview(&self) -> Vec<Line> {
        let r = self.r;
        let mut out = Vec::new();
        if !r.images.is_empty() {
            out.push(Line::of(format!("would remove {}", images_said(r))));
            out.extend(image_rows(r));
        }
        if self.takes_volumes() {
            out.push(Line::of(format!("would remove {}", volumes_said(r))));
            out.extend(volume_rows(r, self.now_ms, self.origins));
        } else if !self.volumes {
            let l = Line::of("would keep every volume");
            out.push(match self.unused_volumes {
                Some(n) if n > 0 => l.dim(format!(" (add --volumes to include the {n} unused)")),
                _ => l,
            });
        }
        out.push(Line::of(if self.nothing() {
            "nothing to remove"
        } else {
            NOTHING_REMOVED
        }));
        out
    }

    /// Before removing: what will go. With volumes, that they are data.
    #[must_use]
    pub fn warning(&self) -> Vec<Line> {
        let r = self.r;
        let mut out = Vec::new();
        if !r.images.is_empty() {
            out.push(Line::of(format!("will remove {}", images_said(r))));
            if !self.takes_volumes() {
                out.extend(image_rows(r));
            }
        }
        if self.takes_volumes() {
            out.push(Line::of(format!("will remove {}", volumes_said(r))));
            out.extend(volume_rows(r, self.now_ms, self.origins));
            out.push(Line::of("A volume is data. This cannot be undone."));
        }
        out
    }

    /// The question before volumes go: their word, typed.
    #[must_use]
    pub fn typed_question(&self) -> Line {
        Line::of("Type the word ")
            .bright(VOLUMES_WORD)
            .text(" to go on: ")
    }

    /// With no one to ask: exit 9, naming the flags that proceed.
    #[must_use]
    pub fn needs_a_yes(&self, inv: &Invocation) -> Problem {
        if self.takes_volumes() {
            let n = count(self.r.volumes.len(), "volume", "volumes");
            let p = Problem::new(
                codes::NEEDS_YES,
                format!("removing {n} needs the word {VOLUMES_WORD} typed at a terminal"),
            );
            let rows = volume_rows(self.r, self.now_ms, self.origins);
            rows.iter()
                .fold(p, |p, row| p.note(row.plain().trim_start()))
                .note("a volume is data, and this cannot be undone")
                .fix(inv.cmd("clean --volumes -y --force"))
        } else {
            let p = Problem::new(
                codes::NEEDS_YES,
                format!("removing {} needs a yes", images_said(self.r)),
            );
            let rows = image_rows(self.r);
            rows.iter()
                .fold(p, |p, row| p.note(row.plain().trim_start()))
                .fix(inv.cmd("clean -y"))
        }
    }
}

/// `✓  removed 6 images and 1 volume · 5.7 GB back`, or that there was nothing.
#[must_use]
pub fn removed(r: &DiskReclaimView) -> Line {
    if r.images.is_empty() && r.volumes.is_empty() {
        return Mark::TICK.line().text("  nothing to give back");
    }
    let mut what = Vec::new();
    if !r.images.is_empty() {
        what.push(count(r.images.len(), "image", "images"));
    }
    if !r.volumes.is_empty() {
        what.push(count(r.volumes.len(), "volume", "volumes"));
    }
    Mark::TICK.line().text(format!(
        "  removed {} · {} back",
        what.join(" and "),
        bytes(r.bytes)
    ))
}

#[cfg(test)]
#[path = "disk_tests.rs"]
mod tests;
