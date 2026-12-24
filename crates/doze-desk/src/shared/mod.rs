//! The containers several stacks share, as the app shows them: which there are, what each is called, who has a part in
//! it, its row and its page in Containers, and the questions asked before what touches other stacks. What is read is
//! doze's own daemon for them ([`crate::Hub::sharing`]) and the stacks that use them; it is never shown as a stack.
//!
//! doze can count the connections of a shared container but not tell which stack one is from: nothing here says so.

mod asks;
mod group;
mod page;

pub use asks::{
    FORGET, PartAt, SharedAct, Turned, forget_dialog, left_alone, refused, reset_all_dialog,
    reset_part_dialog, sleep_dialog, turned_dialog,
};
pub use group::{GROUP, engine_name, group, lead};
pub use page::{Act, Connect, SharedPage, UserRow, Way, Why, page, sleeps};

use crate::view::StackView;
use doze_control::shared::same_image;
use doze_control::{InstanceView, UsedBy, words as wire};
use doze_display::{self as words, Instance, Part, SHARED_MARK, Snapshot};
use doze_projects::StackKey;

/// What the shared containers are read from.
#[derive(Clone, Copy)]
pub struct Seen<'a> {
    /// doze's own daemon for them; `None` while it does not run.
    pub owner: Option<&'a StackView>,
    /// Every stack the app knows, running or not.
    pub stacks: &'a [StackView],
    /// Whether a project's folder is still there.
    pub folder: &'a dyn Fn(&str) -> bool,
}

impl std::fmt::Debug for Seen<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Seen")
            .field("owner", &self.owner.map(|o| &o.name))
            .field("stacks", &self.stacks.len())
            .finish_non_exhaustive()
    }
}

/// Whether the folder `dir` is on disk.
#[must_use]
pub fn on_disk(dir: &str) -> bool {
    std::path::Path::new(dir).is_dir()
}

/// One stack that has a part in a shared container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub stack: String,
    pub dir: String,
    pub part: Part,
    /// Why its setup failed.
    pub why: String,
    /// Its project's folder is not there any more; its data is.
    pub gone: bool,
    /// The stack, when the app knows one in that folder, and whether it runs.
    pub key: Option<StackKey>,
    pub running: bool,
    /// What the stack calls it (`db`), when the app knows the stack.
    pub calls_it: String,
}

/// One shared container.
#[derive(Debug, Clone, PartialEq)]
pub struct Shared {
    /// The image as asked for, with its tag: what tells two apart, and what its page is opened by.
    pub image: String,
    /// `postgres:18`, `valkey:9`: the image's last word and its tag.
    pub name: String,
    /// Its block at doze's own daemon, which the acts name; empty while nobody says.
    pub block: String,
    /// The container's own state, as every stack that has its part made is told it.
    pub view: InstanceView,
    pub users: Vec<User>,
    /// Each stack has a user and a password of its own here, as the URL of one that uses it says. The container's own
    /// URL never says it: nobody signs in as the server's owner.
    pub signs_in: bool,
}

/// The image with a tag, as a shared container's page is opened by it. No container's name has a `:`, so the two are
/// never one.
#[must_use]
pub fn key(image: &str) -> String {
    let last = image.rsplit('/').next().unwrap_or(image);
    if last.contains([':', '@']) {
        image.to_owned()
    } else {
        format!("{image}:latest")
    }
}

/// Whether `open` (what a page of Containers was opened by) is a shared container's image, not a container's name.
#[must_use]
pub fn is_key(open: &str) -> bool {
    open.contains(':')
}

/// `postgres:18` of `docker.io/library/postgres:18`: what it is called where two versions may be meant.
#[must_use]
pub fn short(image: &str) -> &str {
    image.rsplit('/').next().unwrap_or(image)
}

/// `postgres` of `postgres:18` and of `docker.io/library/postgres:18`: what it is called in a sentence.
#[must_use]
pub fn called(image: &str) -> &str {
    let last = image.rsplit('/').next().unwrap_or(image);
    last.split([':', '@']).next().unwrap_or(last)
}

fn part_of(u: &UsedBy) -> Part {
    match u {
        UsedBy {
            resetting: true, ..
        } => Part::Resetting,
        UsedBy { made: true, .. } => Part::Made,
        UsedBy { why, .. } if !why.is_empty() => Part::Failed,
        _ => Part::Waiting,
    }
}

impl Shared {
    fn new(image: &str, block: &str, view: &InstanceView, seen: Seen<'_>) -> Shared {
        let image = key(image);
        let users = view
            .used_by
            .iter()
            .map(|u| {
                let st = seen.stacks.iter().find(|s| s.dir == u.dir);
                let its = st.and_then(|s| {
                    let mut all = s.instances.iter();
                    all.find(|v| same_image(&v.shared, &image))
                });
                User {
                    stack: u.stack.clone(),
                    dir: u.dir.clone(),
                    part: part_of(u),
                    why: u.why.clone(),
                    gone: !(seen.folder)(&u.dir),
                    key: st.map(|s| s.key.clone()),
                    running: st.is_some_and(|s| s.running),
                    calls_it: its.map(|v| v.name.clone()).unwrap_or_default(),
                }
            })
            .collect();
        Shared {
            signs_in: seen
                .stacks
                .iter()
                .flat_map(|s| s.instances.iter())
                .any(|v| same_image(&v.shared, &image) && user_of(&v.url).is_some()),
            name: image.rsplit('/').next().unwrap_or(&image).to_owned(),
            block: block.to_owned(),
            view: InstanceView {
                shared: image.clone(),
                // Its state here is its own, not one stack's part of it.
                used_by: vec![UsedBy {
                    made: true,
                    ..UsedBy::default()
                }],
                ..view.clone()
            },
            image,
            users,
        }
    }

    /// It as the words read it.
    #[must_use]
    pub fn words(&self) -> Instance {
        wire::instance(&self.view)
    }

    /// The stacks whose project is still there.
    pub fn using(&self) -> impl Iterator<Item = &User> {
        self.users.iter().filter(|u| !u.gone)
    }
}

/// Who a URL signs in as: `postgres` of `postgres://postgres:…@host/db`.
fn user_of(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let (who, _) = rest.split('/').next()?.rsplit_once('@')?;
    who.split(':').next().filter(|u| !u.is_empty())
}

/// Every shared container there is, by name: what doze's own daemon runs, then what a stack asks for and that daemon
/// does not say (it is away, or was not asked yet), which reads "restarting".
#[must_use]
pub fn all(seen: Seen<'_>) -> Vec<Shared> {
    let live = seen.owner.is_some_and(|o| o.link.is_live());
    let mut out: Vec<Shared> = seen
        .owner
        .into_iter()
        .flat_map(|o| o.instances.iter().map(move |v| (o, v)))
        .filter(|(_, v)| !v.run.is_empty() && v.kind != "task")
        .map(|(o, v)| {
            let mut v = v.clone();
            if !live {
                SHARED_MARK.clone_into(&mut v.state);
            }
            if v.idle_after.is_zero() {
                v.idle_after = doze_control::GoDuration::from_std(o.idle_timeout);
            }
            Shared::new(&v.run.clone(), &v.name.clone(), &v, seen)
        })
        .collect();
    for st in seen.stacks {
        for v in st.instances.iter().filter(|v| !v.shared.is_empty()) {
            let mine = UsedBy {
                stack: st.name.clone(),
                dir: st.dir.clone(),
                ..UsedBy::default()
            };
            match out.iter_mut().find(|s| same_image(&s.image, &v.shared)) {
                Some(s) if !s.block.is_empty() => {}
                Some(s) => {
                    let more = Shared::new(&v.shared, "", &with(&[mine], v), seen);
                    s.users.extend(more.users);
                }
                None => out.push(Shared::new(&v.shared, "", &with(&[mine], v), seen)),
            }
        }
    }
    // Two of one last word are told apart by the whole image.
    let names: Vec<String> = out.iter().map(|s| s.name.clone()).collect();
    for s in &mut out {
        if names.iter().filter(|n| **n == s.name).count() > 1 {
            s.name.clone_from(&s.image);
        }
    }
    out.sort_by(|a, b| words::natural_cmp(&a.name, &b.name).then_with(|| a.image.cmp(&b.image)));
    out
}

/// The view of a container only a stack that uses it speaks of.
fn with(used_by: &[UsedBy], v: &InstanceView) -> InstanceView {
    InstanceView {
        state: SHARED_MARK.to_owned(),
        used_by: used_by.to_vec(),
        // The stack's own URL is its own.
        url: String::new(),
        ..v.clone()
    }
}

/// The one of `image`, among `all`.
#[must_use]
pub fn find<'a>(all: &'a [Shared], image: &str) -> Option<&'a Shared> {
    all.iter().find(|s| same_image(&s.image, image))
}

/// A snapshot that holds nothing: what the words of a container alone are read against.
fn alone(v: &Instance) -> Snapshot {
    Snapshot {
        idle_timeout: v.idle_after,
        instances: Vec::new(),
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
