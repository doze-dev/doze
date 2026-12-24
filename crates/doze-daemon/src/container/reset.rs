//! What a reset of a container block deletes, and what it leaves. A block owns its container, the volumes doze made for
//! it and the unnamed volumes the engine made for its container; everything else it uses is left and said:
//!
//! | What the block uses                                     | A reset                                     |
//! |---------------------------------------------------------|---------------------------------------------|
//! | its container (this stack's and this block's labels)    | removed                                     |
//! | a volume labelled with this stack and this block        | removed                                     |
//! | one so labelled that doze.hcl no longer names           | removed, and said to be so                  |
//! | a volume labelled with this stack and no block          | removed, unless another block names it too  |
//! | an unnamed volume of its container (an image's `VOLUME`)| removed, unless another container mounts it |
//! | a volume with no stack label, or another stack's, or another block's | left                           |
//! | a folder of this machine (`mount`)                      | left                                        |
//! | its own volume, mounted by another container            | the reset is refused: nothing is removed    |
//! | a container of its name that this block did not make    | the reset is refused: nothing is removed    |
//! | all of it, with another project folder (`namesake.rs`)   | the reset is refused: nothing is removed    |
//!
//! A volume's labels are written once, when it is made, so they say who made it; a name alone proves nothing (anyone
//! can make a volume called `shop-db-data`). One made before volumes were labelled with their block carries the stack
//! alone; its name says the block, except where two blocks of the stack spell the same one (`a-b` with `c`, `a` with
//! `b-c`), and then it is left.

use super::request::{BLOCK_LABEL, STACK_LABEL, Want};
use doze_containers_proto::control::{ContainerView, VolumeView};
use doze_control::{ResetItemView, ResetView};
use doze_runspec::Mount;

/// What a reset will delete, written in the note that it is under way, so the daemon that finishes a reset cut short
/// knows what a container already removed had. Any instance's note may say it was off; the rest is a container's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Owed {
    /// The volumes, by the engine's name.
    pub(crate) volumes: Vec<String>,
    /// The instance was turned off before the reset: one that is done puts it back as it was, and by then it is off
    /// either way.
    pub(crate) off: bool,
    /// The folder is done with, and the instance has run since: it was a container when the reset began and is something
    /// else now, so only the volumes are owed, for when it is a container again.
    pub(crate) folder_done: bool,
}

impl Owed {
    /// What the person who asked for the reset agreed to lose: the volumes the note names, the container and the
    /// block's folder. A note that names no volume was written when there was none, or by a doze whose question named
    /// none.
    pub(crate) fn agreed(&self, want: &Want, data: &std::path::Path) -> Vec<String> {
        let mut names = self.volumes.clone();
        names.push(want.container.clone());
        if !self.folder_done {
            names.push(data.to_string_lossy().into_owned());
        }
        names
    }

    /// As the note holds it: `{"off":true,"volumes":["shop-db-data"]}`; nothing when there is nothing to say.
    pub(crate) fn text(&self) -> String {
        if *self == Owed::default() {
            return String::new();
        }
        let mut v =
            serde_json::Map::from_iter([("volumes".to_owned(), self.volumes.clone().into())]);
        for (key, is) in [("off", self.off), ("folder_done", self.folder_done)] {
            if is {
                v.insert(key.to_owned(), true.into());
            }
        }
        serde_json::Value::Object(v).to_string()
    }

    /// Reads a note. One that is empty or does not read owes nothing by name: what the engine has says the rest.
    pub(crate) fn read(text: &str) -> Owed {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
            return Owed::default();
        };
        let names = v.get("volumes").and_then(serde_json::Value::as_array);
        let is = |key: &str| v.get(key).and_then(serde_json::Value::as_bool) == Some(true);
        Owed {
            volumes: names
                .into_iter()
                .flatten()
                .filter_map(|n| n.as_str().map(str::to_owned))
                .collect(),
            off: is("off"),
            folder_done: is("folder_done"),
        }
    }
}

/// What the engine has of a block's, sorted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// Its container's id.
    pub(super) container: Option<String>,
    pub(crate) deletes: Vec<ResetItemView>,
    pub(crate) leaves: Vec<ResetItemView>,
    pub(crate) owed: Owed,
    /// It starts empty: nothing it writes to is left, where its old data could be.
    pub(crate) empty: bool,
}

/// A reset that did not finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NotReset {
    pub(crate) why: String,
    /// Something may be deleted already: what is left is not data to start on.
    pub(crate) begun: bool,
}

impl NotReset {
    /// Before anything was deleted.
    pub(crate) fn before(why: String) -> NotReset {
        NotReset { why, begun: false }
    }

    /// Once deleting had begun.
    pub(crate) fn midway(why: String) -> NotReset {
        NotReset { why, begun: true }
    }
}

impl super::ContainerPlanner {
    /// While a reset of the block is not finished: why nothing starts, and the way on.
    pub(super) fn half_reset(&self) -> Option<String> {
        self.want.resetting.is_file().then(|| {
            format!(
                "a reset of it is not finished, and nothing starts on what is left of its data: `doze reset {}` finishes it",
                self.want.block
            )
        })
    }
}

/// What a reset of an instance that was a container, and is something else now, did: its `folder` went, and the volumes
/// `owed` are left, for only a container's block is known to own them.
pub(crate) fn was_container(owed: &Owed, folder: Option<ResetItemView>) -> ResetView {
    let left = |name: &String| {
        ResetItemView::new("volume", name)
            .because("of the container it was: doze deletes it when it is one again")
    };
    ResetView {
        deletes: folder.into_iter().collect(),
        leaves: owed.volumes.iter().map(left).collect(),
        empty: true,
        ..ResetView::default()
    }
}

/// Why nothing is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Refusal {
    /// The container of its name was not made by this block.
    NotOurs(String),
    /// Its volume is mounted by another container (its id) too.
    InUse { volume: String, by: String },
}

/// Who made a volume the block names.
enum Maker {
    ThisBlock,
    Other(String),
}

/// Sorts what the engine has: `container` is the one of the block's name, `all` every volume, `owed` what an earlier
/// reset that was cut short still has to remove, and what a person agreed to lose.
pub(super) fn sort(
    want: &Want,
    container: Option<&ContainerView>,
    all: &[VolumeView],
    owed: &Owed,
) -> Result<Found, Refusal> {
    // Only what is proven to be the block's now is owed on: a name in the note may since be someone else's volume.
    let mut out = Found::default();
    out.owed.off = owed.off;
    if let Some(c) = container {
        if !made_by(&c.request.labels, want) {
            return Err(Refusal::NotOurs(c.name.clone()));
        }
        out.container = Some(c.id.clone());
        out.deletes.push(ResetItemView::new("container", &c.name));
    }
    let mut writes_to_left = false;
    for name in &want.volumes {
        let Some(v) = all.iter().find(|v| &v.name == name) else {
            // Not made yet, or removed by a reset cut short: the next start makes it, empty.
            continue;
        };
        match maker(v, want) {
            Maker::ThisBlock => out.take(v, container, "")?,
            Maker::Other(why) => {
                writes_to_left |= writable(want, name);
                out.leaves
                    .push(ResetItemView::new("volume", name).because(why));
            }
        }
    }
    // Its data under a name it had before: left alone it would come back, with the old rows, when the name does.
    let dropped = |v: &&VolumeView| {
        !v.anonymous && made_by(&v.labels, want) && !want.volumes.contains(&v.name)
    };
    for v in all.iter().filter(dropped) {
        out.take(v, container, "doze.hcl no longer names it")?;
    }
    for v in all.iter().filter(|v| unnamed_of(v, container, owed)) {
        if other_user(v, container).is_some() {
            out.leaves.push(
                ResetItemView::new("unnamed volume", &v.name)
                    .because("another container mounts it"),
            );
        } else {
            out.take(v, container, "")?;
        }
    }
    for m in &want.request.mounts {
        if let Mount::Bind {
            source, read_only, ..
        } = m
        {
            writes_to_left |= !read_only;
            out.leaves
                .push(ResetItemView::new("folder", source).because("a folder of this machine"));
        }
    }
    // With nowhere else to write, what it wrote was in the container itself, which goes.
    out.empty = !writes_to_left;
    Ok(out)
}

impl Found {
    /// `v` is deleted, unless another container mounts it. `why`: what to say of one the block does not name.
    fn take(
        &mut self,
        v: &VolumeView,
        container: Option<&ContainerView>,
        why: &str,
    ) -> Result<(), Refusal> {
        if let Some(by) = other_user(v, container) {
            return Err(Refusal::InUse {
                volume: v.name.clone(),
                by: by.to_owned(),
            });
        }
        let what = if v.anonymous {
            "unnamed volume"
        } else {
            "volume"
        };
        self.deletes.push(ResetItemView {
            bytes: i64::try_from(v.bytes).unwrap_or(i64::MAX),
            why: why.to_owned(),
            ..ResetItemView::new(what, &v.name)
        });
        self.owed.volumes.push(v.name.clone());
        Ok(())
    }
}

fn made_by(labels: &std::collections::BTreeMap<String, String>, want: &Want) -> bool {
    labels.get(STACK_LABEL) == Some(&want.stack) && labels.get(BLOCK_LABEL) == Some(&want.block)
}

/// Who made `v`, by its labels (the module doc's table).
fn maker(v: &VolumeView, want: &Want) -> Maker {
    let (stack, block) = (v.labels.get(STACK_LABEL), v.labels.get(BLOCK_LABEL));
    match (stack, block, want.rivals.get(&v.name)) {
        (None, ..) => Maker::Other("not made by doze".into()),
        (Some(s), ..) if *s != want.stack => Maker::Other(format!("the stack {s} made it")),
        (_, Some(b), _) if *b != want.block => Maker::Other(format!("made for {b}")),
        (_, None, Some(rival)) => Maker::Other(format!("{rival} names it too")),
        _ => Maker::ThisBlock,
    }
}

/// A container that mounts `v` and is not the block's own.
fn other_user<'a>(v: &'a VolumeView, container: Option<&ContainerView>) -> Option<&'a str> {
    let own = |u: &str| container.is_some_and(|c| c.id == u || c.name == u);
    v.used_by.iter().map(String::as_str).find(|u| !own(u))
}

/// `v` is an unnamed volume of the block's container, or was when a reset that was cut short began, or when a person
/// was asked.
fn unnamed_of(v: &VolumeView, container: Option<&ContainerView>, owed: &Owed) -> bool {
    let mounted = |c: &ContainerView| {
        c.request
            .mounts
            .iter()
            .any(|m| matches!(m, Mount::Volume { name: Some(n), .. } if *n == v.name))
            || v.used_by.contains(&c.id)
    };
    v.anonymous && (container.is_some_and(mounted) || owed.volumes.contains(&v.name))
}

/// The block mounts the volume `name` to write to it.
fn writable(want: &Want, name: &str) -> bool {
    want.request.mounts.iter().any(
        |m| matches!(m, Mount::Volume { name: Some(n), read_only, .. } if n == name && !read_only),
    )
}

#[cfg(test)]
mod tests;
