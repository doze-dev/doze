//! The containers several stacks share, as the app shows them: which there are, who uses each, its row and its page in
//! Containers, and the questions asked before what touches other stacks. What is read is doze's own daemon for them
//! ([`crate::Hub::sharing`]) and the stacks that use them; it is never shown as a stack.
//!
//! doze shares a container as it is and knows nothing of what is inside. It can count the connections of one but not
//! tell which stack one is from: nothing here says so.

mod asks;
mod differs;
mod group;
mod page;

pub use asks::{
    LET_GO, SharedAct, Turned, delete_dialog, left_alone, let_go_dialog, refused, reset_dialog,
    sleep_dialog, turned_dialog,
};
pub use differs::{Differs, differs_dialog};
pub use group::{GROUP, counted, engine_name, group, lead, unread};
pub use page::{Connect, SharedPage, UserRow, Why, page, sleeps};

use crate::view::StackView;
use doze_containers_view::Container;
use doze_containers_view::Invocation;
use doze_containers_view::verbs::stack_of;
use doze_control::{InstanceView, ShareProject, words as wire};
use doze_display::{self as words, Instance, REFUSED, SHARED_MARK, STOPPED, Snapshot, UNKNOWN};
use doze_projects::StackKey;

/// What the shared containers are read from.
#[derive(Clone, Copy)]
pub struct Seen<'a> {
    /// doze's own daemon for them, or the record while it does not run; `None` when neither says anything.
    pub owner: Option<&'a StackView>,
    /// Every stack the app knows, running or not.
    pub stacks: &'a [StackView],
    /// The containers as the engine has them: how one that is stopped came to be so.
    pub engine: &'a [Container],
    /// What is left of a project's folder.
    pub folder: &'a dyn Fn(&str) -> Folder,
}

impl std::fmt::Debug for Seen<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Seen")
            .field("owner", &self.owner.map(|o| &o.name))
            .field("stacks", &self.stacks.len())
            .finish_non_exhaustive()
    }
}

/// A project's folder, as far as its use of a shared container goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Folder {
    /// It has a doze.hcl.
    Project,
    /// It is there without one: on another git branch, or the file was deleted.
    NoFile,
    /// It is not there.
    Gone,
}

/// The folder `dir`, looked at on disk.
#[must_use]
pub fn on_disk(dir: &str) -> Folder {
    let dir = std::path::Path::new(dir);
    if !dir.is_dir() {
        Folder::Gone
    } else if doze_projects::shared::without_file(dir) {
        Folder::NoFile
    } else {
        Folder::Project
    }
}

/// One stack that uses a shared container. One whose folder is gone uses nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub stack: String,
    pub dir: String,
    /// The stack, when the app knows one in that folder, and whether it runs.
    pub key: Option<StackKey>,
    pub running: bool,
    /// It does not run, and its folder has no doze.hcl now: a person can let go of it.
    pub unwritten: bool,
    /// Where that stack reaches it by names of its own, one for each block, while it runs.
    pub at: Vec<String>,
}

/// One shared container.
#[derive(Debug, Clone, PartialEq)]
pub struct Shared {
    /// Its name, the only thing that tells two apart: two may run one image.
    pub name: String,
    pub image: String,
    /// doze's own daemon says it; `false` while that is away and only the stacks that ask for it do.
    pub known: bool,
    /// The record says it, because that daemon does not run.
    pub recorded: bool,
    pub view: InstanceView,
    pub users: Vec<User>,
}

/// Before a shared container's name where a page of Containers is opened by one name or the other: no container's own
/// name has a `:`, so `postgres-18` made by hand and the shared `postgres-18` are never one.
const KEY: &str = "shared:";

/// What the page of the shared container `name` is opened by.
#[must_use]
pub fn key(name: &str) -> String {
    format!("{KEY}{name}")
}

/// The shared container's name, when `open` (what a page of Containers was opened by) is one's key.
#[must_use]
pub fn name_of(open: &str) -> Option<&str> {
    open.strip_prefix(KEY)
}

/// Whether `open` is a shared container's key, not a container's name.
#[must_use]
pub fn is_key(open: &str) -> bool {
    name_of(open).is_some()
}

impl Shared {
    fn new(known: bool, view: &InstanceView, used_by: &[ShareProject], seen: Seen<'_>) -> Shared {
        let name = if known { &view.name } else { &view.shared };
        let users = used_by
            .iter()
            .filter_map(|u| {
                let folder = (seen.folder)(&u.dir);
                let st = seen.stacks.iter().find(|s| s.dir == u.dir);
                let running = st.is_some_and(|s| s.running);
                let own = |v: &&InstanceView| v.shared == *name && !v.shared_address.is_empty();
                let blocks = st
                    .filter(|_| running)
                    .into_iter()
                    .flat_map(|s| s.instances.iter());
                let at = blocks.filter(own).map(|v| v.address.clone()).collect();
                (folder != Folder::Gone).then(|| User {
                    stack: u.name.clone(),
                    dir: u.dir.clone(),
                    key: st.map(|s| s.key.clone()),
                    running,
                    unwritten: folder == Folder::NoFile && !running,
                    at,
                })
            })
            .collect();
        Shared {
            name: name.clone(),
            image: view.run.clone(),
            known,
            recorded: known && seen.owner.is_some_and(|o| !o.running),
            view: InstanceView {
                shared: name.clone(),
                used_by: Vec::new(),
                ..view.clone()
            },
            users,
        }
    }

    /// What its page is opened by.
    #[must_use]
    pub fn key(&self) -> String {
        key(&self.name)
    }

    /// The folders of those that a person can let go of.
    #[must_use]
    pub fn unwritten(&self) -> Vec<String> {
        let all = self.users.iter().filter(|u| u.unwritten);
        all.map(|u| u.dir.clone()).collect()
    }

    /// Whether it can be deleted: nobody uses it but those that a person can let go of.
    #[must_use]
    pub fn deletable(&self) -> bool {
        self.users.iter().all(|u| u.unwritten)
    }

    /// It as the words read it.
    #[must_use]
    pub fn words(&self) -> Instance {
        wire::instance(&self.view)
    }
}

/// What a running stack among `stacks` says of the container `name` while its daemon does not answer: that it is on its way
/// back, or was stopped (`doze_control::shared::said` worked it out).
fn told_to_stacks<'a>(stacks: &'a [StackView], name: &str) -> Option<&'a str> {
    let running = stacks.iter().filter(|s| s.running);
    let mut views = running.flat_map(|s| s.instances.iter());
    let word =
        |v: &&InstanceView| v.shared == name && [SHARED_MARK, STOPPED].contains(&v.state.as_str());
    views.find(word).map(|v| v.state.as_str())
}

/// Every shared container there is, by name: what doze's own daemon runs, or its record has, then what a stack asks for
/// and neither says, in that stack's own word for it.
#[must_use]
pub fn all(seen: Seen<'_>) -> Vec<Shared> {
    // The record says what it knows too. A daemon that does not answer says nothing that still holds: the daemon of a
    // stack that uses the container brings it back. With no such stack it has ended because nobody needs it, and its last
    // word stands until the record is read.
    let live = seen.owner.is_some_and(|o| o.link.is_live() || !o.running);
    let needed = |v: &InstanceView| {
        let uses = |s: &StackView| s.running && v.used_by.iter().any(|u| u.dir == s.dir);
        seen.stacks.iter().any(uses)
    };
    let mut out: Vec<Shared> = seen
        .owner
        .into_iter()
        .flat_map(|o| o.instances.iter().map(move |v| (o, v)))
        .filter(|(_, v)| !v.run.is_empty() && v.kind != "task")
        .map(|(o, v)| {
            let mut v = v.clone();
            if !live && needed(&v) {
                SHARED_MARK.clone_into(&mut v.state);
            }
            if !o.running {
                ended_by_itself(&mut v, seen.engine);
                let rests = matches!(wire::look(&v), words::Look::Asleep | words::Look::Unknown);
                if let Some(word) = told_to_stacks(seen.stacks, &v.name).filter(|_| rests) {
                    word.clone_into(&mut v.state);
                    v.last_error.clear();
                }
            }
            if v.idle_after.is_zero() {
                v.idle_after = doze_control::GoDuration::from_std(o.idle_timeout);
            }
            Shared::new(true, &v, &v.used_by, seen)
        })
        .collect();
    for st in seen.stacks {
        for v in st.instances.iter().filter(|v| !v.shared.is_empty()) {
            let mine = [ShareProject {
                name: st.name.clone(),
                dir: st.dir.clone(),
            }];
            let word = match v.state.as_str() {
                its @ (STOPPED | REFUSED | UNKNOWN) => its,
                _ => SHARED_MARK,
            };
            let asked = InstanceView {
                state: word.to_owned(),
                // The stack's own URL is its own.
                url: String::new(),
                // So is its own name for it.
                address: match v.shared_address.as_str() {
                    "" => v.address.clone(),
                    common => common.to_owned(),
                },
                shared_address: String::new(),
                ..v.clone()
            };
            match out.iter_mut().find(|s| s.name == v.shared) {
                Some(s) if s.known => {}
                // Two blocks of one stack may ask for one container.
                Some(s) if s.users.iter().any(|u| u.dir == st.dir) => {}
                Some(s) => {
                    let more = Shared::new(false, &asked, &mine, seen);
                    s.users.extend(more.users);
                }
                None => out.push(Shared::new(false, &asked, &mine, seen)),
            }
        }
    }
    out.sort_by(|a, b| words::natural_cmp(&a.name, &b.name));
    out
}

/// `v` of the record, which calls each asleep: one that ended by itself, by the engine, says so instead.
fn ended_by_itself(v: &mut InstanceView, engine: &[Container]) {
    let its = |c: &&Container| {
        stack_of(c).is_some_and(|(s, b)| s == doze_projects::shared::NAME && b == v.name)
    };
    let c = engine.iter().find(its);
    let c = c.filter(|c| doze_containers_view::shared::put_down(c) == Some(false));
    let said = c.and_then(|c| doze_containers_view::ending::sentence(c, &Invocation::DOZE));
    if let Some(why) = said.filter(|_| wire::look(v) == words::Look::Asleep) {
        "failed".clone_into(&mut v.state);
        v.last_error = why;
    }
}

/// The one a page was opened by, among `all`: by its key, or its name.
#[must_use]
pub fn find<'a>(all: &'a [Shared], open: &str) -> Option<&'a Shared> {
    let name = name_of(open).unwrap_or(open);
    all.iter().find(|s| s.name == name)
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
pub(crate) mod tests;
