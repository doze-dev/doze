//! Whose program listens at a port of this machine: one of the trees that doze started, or another's. A connection that is
//! answered does not tell it.
//!
//! | Who listens there                                                  | Said            |
//! |--------------------------------------------------------------------|-----------------|
//! | a process under a tree's first, or that carries its token          | [`Whose::Its`]  |
//! | another process of this person's                                   | [`Whose::Other`] |
//! | both, and a connection to 127.0.0.1 reaches the other              | [`Whose::Other`] |
//! | another person's process, or one whose environment is not shown    | [`Whose::Unsaid`] |
//! | anybody, on Windows                                                | [`Whose::Unsaid`] |
//!
//! macOS lets one program listen at 127.0.0.1 and another at every address, at one port: a connection to 127.0.0.1 then
//! reaches the first. No program is started to look. The trees are looked at first, and the rest of the machine only when
//! that does not settle it.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
use linux::Look;
#[cfg(target_os = "macos")]
use macos::Look;

/// Whose program answers at a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    Its,
    /// The process that has it.
    Other(u32),
    /// The system does not say, or nobody listens.
    Unsaid,
}

/// A tree of processes that doze started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    /// Its first process, which leads its group.
    pub pid: u32,
    /// What its processes carry ([`crate::identity::carries`]).
    pub token: String,
}

/// Where a program listens, the one that a connection to 127.0.0.1 reaches last.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum At {
    /// At `::1` or every address of IPv6 alone: a connection to 127.0.0.1 does not reach it.
    Six,
    Every,
    Here,
}

/// Whose program answers at TCP `port` of 127.0.0.1: one of `trees`, or another. It reads the process table: not for a
/// runtime's worker.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[must_use]
pub fn whose(port: u16, trees: &[Started]) -> Whose {
    let Some(mut look) = Look::at_port(port) else {
        return Whose::Unsaid;
    };
    let under = trees.iter().flat_map(|t| crate::meters::pids_under(t.pid));
    let under: Vec<u32> = under.collect();
    let mut its = under.iter().filter_map(|p| look.at(*p)).max();
    if its == Some(At::Here) || (its.is_some() && look.only_one()) {
        return Whose::Its;
    }
    let mut other: Option<(At, u32)> = None;
    let mut untold = None;
    for pid in crate::identity::own().unwrap_or_default() {
        if under.contains(&pid) {
            continue;
        }
        let Some(at) = look.at(pid) else {
            continue;
        };
        match of_any(trees, pid) {
            Some(true) => its = its.max(Some(at)),
            Some(false) if other.is_none_or(|(o, _)| o < at) => other = Some((at, pid)),
            Some(false) => {}
            // It may be the child of another that is told here, which has its socket until it starts its own program.
            None => untold = untold.max(Some(at)),
        }
    }
    match other {
        Some((at, _)) if untold > Some(at) => Whose::Unsaid,
        Some((at, pid)) if its.is_none_or(|i| i < at) => Whose::Other(pid),
        None if untold > its => Whose::Unsaid,
        _ if its.is_some() => Whose::Its,
        _ => Whose::Unsaid,
    }
}

/// No list of what listens is read here.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
#[must_use]
pub fn whose(_port: u16, _trees: &[Started]) -> Whose {
    Whose::Unsaid
}

/// Whether `pid`, which is under none of `trees` any more, came of one; `None`: its environment is not shown.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn of_any(trees: &[Started], pid: u32) -> Option<bool> {
    for t in trees {
        let in_group = || crate::identity::group_members(t.pid).is_ok_and(|g| g.contains(&pid));
        if crate::identity::carries(pid, &t.token)? || in_group() {
            return Some(true);
        }
    }
    // macOS shows no environment at all of the system's own programs.
    let env = crate::identity::environment(pid)?;
    (!env.is_empty()).then_some(false)
}
