//! What a project that asks for a shared container gets, on the record as it is: one function, whether the ask is meant
//! or only asks what would be said (`ShareAsk::check`), so the two never say different things.
//!
//! | on the record | settings | another project uses it | then |
//! |---------------|----------|-------------------------|------|
//! | nothing       | any      |                         | [`Verdict::New`] |
//! | it            | the same |                         | [`Verdict::Same`] |
//! | it            | others   | no                      | [`Verdict::Change`] |
//! | it            | others   | yes, and a person agreed | [`Verdict::Change`] |
//! | it            | others   | yes                     | [`Verdict::Differs`]: nothing is changed |
//! | it, and the project uses it | none said |          | [`Verdict::Same`]: as it is now |
//! | nothing, or the project does not use it | none said | | an error |

use super::store::{Shared, Shut, Users};
use super::words;
use doze_config::SharedSettings;
use doze_control::{ShareDiffers, ShareProject};

/// What is asked.
#[derive(Debug, Clone)]
pub(super) struct Wanted {
    pub name: String,
    /// `None`: as it is now, whatever its settings.
    pub settings: Option<SharedSettings>,
    pub project: ShareProject,
    /// A person agreed that it is changed for every project.
    pub change: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict {
    New,
    /// `joined`: the project did not use it before.
    Same {
        joined: bool,
    },
    /// `was`: what it was made with.
    Change {
        joined: bool,
        was: Box<SharedSettings>,
    },
    Differs(ShareDiffers),
}

/// Judges `w`, and does to the record what that means. `gone` says whether a project's folder is no more: such a one uses
/// nothing.
///
/// # Errors
/// [`NotAUser`], when it was to be as it is.
pub(super) fn judge(
    users: &mut Users,
    w: &Wanted,
    gone: &dyn Fn(&str) -> bool,
) -> Result<Verdict, NotAUser> {
    if let Some(s) = users.get_mut(&w.name) {
        s.projects
            .retain(|p| p.dir == w.project.dir || !gone(&p.dir));
    }
    let Some(settings) = &w.settings else {
        return match users.get(&w.name) {
            Some(s) if s.used_by(&w.project.dir) => Ok(Verdict::Same { joined: false }),
            _ => Err(NotAUser(words::not_a_user(&w.project.name, &w.name))),
        };
    };
    let Some(shared) = users.get_mut(&w.name) else {
        let shared = Shared {
            settings: settings.clone(),
            projects: vec![w.project.clone()],
            ..Shared::default()
        };
        users.insert(w.name.clone(), shared);
        return Ok(Verdict::New);
    };
    let differs = shared.settings.differs(settings);
    let others = shared.projects.iter().filter(|p| p.dir != w.project.dir);
    let others: Vec<ShareProject> = others.cloned().collect();
    if !differs.is_empty() && !others.is_empty() && !w.change {
        return Ok(Verdict::Differs(ShareDiffers {
            projects: others,
            settings: differs,
        }));
    }
    let joined = join(shared, &w.project);
    if differs.is_empty() {
        return Ok(Verdict::Same { joined });
    }
    let was = std::mem::replace(&mut shared.settings, settings.clone());
    let was = Box::new(was);
    Ok(Verdict::Change { joined, was })
}

/// Why nothing is given to a project that did not say its settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NotAUser(pub String);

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
        Verdict::Change { joined, was } => {
            shared.settings = (**was).clone();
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
