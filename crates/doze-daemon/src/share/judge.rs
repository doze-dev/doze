//! What a project that asks for a shared container gets, on the record as it is: one function, whether the ask is meant
//! or only asks what would be said (`ShareAsk::check`), so the two never say different things.
//!
//! | on the record | settings | another project uses it | then |
//! |---------------|----------|-------------------------|------|
//! | nothing       | any      |                         | [`Verdict::New`] |
//! | it            | the same |                         | [`Verdict::Same`] |
//! | it            | others   | no                      | [`Verdict::Change`]; with another port, nobody else was told the old one, and it moves |
//! | it            | others   | yes, and a person agreed to all of it | [`Verdict::Change`] |
//! | it            | others   | yes                     | [`Verdict::Differs`]: nothing is changed |
//! | it, and the project uses it | none said |          | [`Verdict::Same`]: as it is now |
//! | nothing, or the project does not use it | none said | | [`Not::AUser`] |
//! | settings nobody can read | any | no, or agreed whatever it is | [`Verdict::Change`] |
//! | settings nobody can read | any | yes, or none said | [`Not::Read`] |

use super::kept::Kept;
use super::recalled::Recalled;
use super::store::{Shared, Shut, Users};
use super::words;
use doze_config::SharedSettings;
use doze_control::{ShareDiffers, ShareProject, UnseenVolume};
use std::collections::{BTreeMap, BTreeSet};

/// What is asked.
#[derive(Debug, Clone)]
pub(super) struct Wanted {
    pub name: String,
    /// `None`: as it is now, whatever its settings.
    pub settings: Option<SharedSettings>,
    pub project: ShareProject,
    /// Whether it may be changed for every project.
    pub change: Agreed,
    /// The volumes it has now and would not have with these settings (`unseen.rs`).
    pub unseen: Vec<UnseenVolume>,
    /// Where the project was told it is, when it runs already.
    pub recalled: Recalled,
}

/// What a person agreed to, of a change that others are affected by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Agreed {
    No,
    /// To what they were shown, and no more.
    To(ShareDiffers),
    /// To whatever it is: `--change-shared` in a script, with nothing shown.
    Any,
}

impl Agreed {
    /// As an ask says it.
    pub(super) fn of(change: bool, shown: Option<&ShareDiffers>) -> Agreed {
        match (change, shown) {
            (false, _) => Agreed::No,
            (true, Some(shown)) => Agreed::To(shown.clone()),
            (true, None) => Agreed::Any,
        }
    }

    fn covers(&self, all: &ShareDiffers) -> bool {
        match self {
            Agreed::No => false,
            Agreed::To(shown) => all.is_within(shown),
            Agreed::Any => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict {
    New,
    /// `joined`: the project did not use it before.
    Same {
        joined: bool,
    },
    /// `was`: what it was made with; `others`: another project uses it.
    Change {
        joined: bool,
        others: bool,
        was: Box<Was>,
    },
    Differs(ShareDiffers),
}

/// What a container was, less what others may have changed meanwhile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Was {
    pub settings: Kept,
    port: Option<u16>,
    named: Option<u16>,
    ports: BTreeMap<String, u16>,
    named_ports: BTreeMap<String, u16>,
    by_port: BTreeSet<String>,
}

/// Judges `w`, and does to the record what that means. `gone` says whether a project's folder is no more: such a one uses
/// nothing.
///
/// # Errors
/// [`Not`]: it is not given, and nothing is changed.
pub(super) fn judge(
    users: &mut Users,
    w: &Wanted,
    gone: &dyn Fn(&str) -> bool,
) -> Result<Verdict, Not> {
    if let Some(s) = users.get_mut(&w.name) {
        s.projects
            .retain(|p| p.dir == w.project.dir || !gone(&p.dir));
    }
    let Some(settings) = &w.settings else {
        return match users.get(&w.name) {
            Some(s) if s.used_by(&w.project.dir) => match s.settings.read() {
                Ok(_) => Ok(Verdict::Same { joined: false }),
                Err(why) => Err(Not::Read(why)),
            },
            _ => Err(Not::AUser(words::not_a_user(&w.project.name, &w.name))),
        };
    };
    let Some(shared) = users.get_mut(&w.name) else {
        let shared = Shared {
            settings: settings.clone().into(),
            projects: vec![w.project.clone()],
            ..Shared::default()
        };
        users.insert(w.name.clone(), shared);
        w.recalled.fill(users, &w.name, true);
        return Ok(Verdict::New);
    };
    let others = shared.projects.iter().filter(|p| p.dir != w.project.dir);
    let others: Vec<ShareProject> = others.cloned().collect();
    let alone = others.is_empty() || w.change == Agreed::Any;
    let differs = match shared.settings.read() {
        Ok(is) => is.differs(settings),
        // Any are others than those.
        Err(_) if alone => vec![String::new()],
        Err(why) => return Err(Not::Read(why)),
    };
    if !differs.is_empty() && !others.is_empty() {
        let all = ShareDiffers {
            projects: others.clone(),
            settings: differs.clone(),
            unseen: w.unseen.clone(),
        };
        if !w.change.covers(&all) {
            return Ok(Verdict::Differs(all));
        }
    }
    let joined = join(shared, &w.project);
    if differs.is_empty() {
        w.recalled.fill(users, &w.name, false);
        return Ok(Verdict::Same { joined });
    }
    let had = shared.settings.read().ok().cloned();
    let was = Was {
        settings: std::mem::replace(&mut shared.settings, settings.clone().into()),
        port: shared.port,
        named: shared.named,
        ports: shared.ports.clone(),
        named_ports: shared.named_ports.clone(),
        by_port: shared.by_port.clone(),
    };
    if let Some(had) = had.filter(|_| others.is_empty()) {
        moved(shared, &had, settings);
    }
    let was = Box::new(was);
    Ok(Verdict::Change {
        joined,
        others: !others.is_empty(),
        was,
    })
}

/// Its only project has it with `settings` now, and not as it `had` it: a port with another number is where that says, and
/// not where it was.
fn moved(shared: &mut Shared, had: &SharedSettings, settings: &SharedSettings) {
    if had.port() != settings.port() {
        (shared.port, shared.named) = (None, None);
        shared.ports.clear();
        shared.named_ports.clear();
        shared.by_port.clear();
    }
    let number = |s: &SharedSettings, name: &str| {
        let its = s.ports().iter().find(|p| p.name == name);
        its.map(|p| p.port)
    };
    let stays = |name: &String, _: &mut u16| number(had, name) == number(settings, name);
    shared.ports.retain(stays);
    shared.named_ports.retain(stays);
}

/// Why it is not given, besides other settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Not {
    /// It was to be as it is, for a project that does not use it.
    AUser(String),
    /// Its settings on the record cannot be read.
    Read(String),
}

/// The project uses it from now on; whether it did not before.
fn join(shared: &mut Shared, project: &ShareProject) -> bool {
    if let Some(p) = shared.projects.iter_mut().find(|p| p.dir == project.dir) {
        p.name.clone_from(&project.name);
        return false;
    }
    shared.projects.push(project.clone());
    // None of its apps can know the data from before.
    if let Some(Shut { quiet }) = &mut shared.shut {
        quiet.insert(project.dir.clone());
    }
    true
}

/// Takes back what [`judge`] did for a container that could not be had then. What others said meanwhile stays.
pub(super) fn undo(users: &mut Users, w: &Wanted, did: &Verdict) {
    let Some(shared) = users.get_mut(&w.name) else {
        return;
    };
    let joined = match did {
        Verdict::New => true,
        Verdict::Same { joined } => *joined,
        Verdict::Change { joined, was, .. } => {
            shared.settings = was.settings.clone();
            (shared.port, shared.named) = (was.port, was.named);
            shared.ports.clone_from(&was.ports);
            shared.named_ports.clone_from(&was.named_ports);
            shared.by_port.clone_from(&was.by_port);
            *joined
        }
        Verdict::Differs(_) => false,
    };
    if joined {
        shared.projects.retain(|p| p.dir != w.project.dir);
    }
    if *did == Verdict::New && shared.projects.is_empty() {
        users.remove(&w.name);
    }
}

#[cfg(test)]
#[path = "judge_tests.rs"]
mod tests;
