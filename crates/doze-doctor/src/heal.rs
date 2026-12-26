//! What one privileged moment did, part by part: every path that asks for the password (`doze doctor --fix`, `doze
//! dns-setup`, `doze trust`, the app's Fix everything) plans the whole repair ([`crate::repair::plan`]), runs it under
//! one prompt, and then says, for each part of the machine doze looks after, whether it was fixed, was already fine,
//! was skipped (and why), or failed (and the one next step). Said again after a second run, every part is "already
//! fine" and nothing ran.

use crate::repair::{Kind, Repair};
use crate::{Machine, domains, https, names};
use doze_names::setup::By;

/// How one part came out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Came {
    Fixed,
    AlreadyFine,
    /// Not done, and why.
    Skipped(String),
    /// Done and still not in place: why, and the one next step.
    Failed(String),
}

/// One part of the machine and how it came out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub part: &'static str,
    pub came: Came,
}

impl Item {
    /// The line a person reads: `✓ fixed: …`, `· already fine: …`, `– skipped: …`, `✗ failed: …`.
    pub fn line(&self) -> String {
        match &self.came {
            Came::Fixed => format!("✓ fixed: {}", self.part),
            Came::AlreadyFine => format!("· already fine: {}", self.part),
            Came::Skipped(why) => format!("– skipped: {}: {why}", self.part),
            Came::Failed(why) => format!("✗ failed: {} — {why}", self.part),
        }
    }
}

/// The parts, by the kind of repair that sets each up, and what a person calls them.
const PARTS: [(Kind, &str); 5] = [
    (
        Kind::Names,
        "the .doze names (network daemon, repair helper, resolver route)",
    ),
    (
        Kind::Https,
        "https:// for the names (the certificate in use, trusted)",
    ),
    (Kind::Domains, "the stacks' domains"),
    (Kind::Forget, "earlier doze certificates whose key is gone"),
    (Kind::Link, "doze on your PATH (/usr/local/bin/doze)"),
];

/// Whether a part is in place now.
fn fine(kind: Kind, r: &Repair, m: &Machine, stacks: &[&domains::StackDomains]) -> bool {
    match kind {
        Kind::Names => names::set_up(m),
        Kind::Https => https::set_up(m),
        Kind::Domains => stacks.iter().all(|s| domains::set_up(m, Some(s))),
        Kind::Forget => https::orphans(m).is_ok_and(|o| o.is_empty()),
        Kind::Link => r.link.as_deref().is_none_or(crate::repair_parts::linked),
    }
}

/// Each part as it came out of a run of `r` (`ran`: the script ran; false for a dry run or nothing to run). The
/// domains are left out with no stack to look at, and the link when none was asked for; a part `r` could not plan is
/// skipped with its reason.
pub fn report(r: &Repair, m: &Machine, stacks: &[&domains::StackDomains], ran: bool) -> Vec<Item> {
    let stack = stacks;
    PARTS
        .iter()
        .filter(|(k, _)| *k != Kind::Domains || stacks.iter().any(|s| !s.domains.is_empty()))
        .filter(|(k, _)| *k != Kind::Link || r.link.is_some())
        .map(|&(kind, part)| {
            let planned = r.parts.iter().any(|p| p.kind == kind);
            let came = if m.zone_off && matches!(kind, Kind::Names | Kind::Https | Kind::Forget) {
                Came::Skipped(format!(
                    "the .doze names are switched off: {}=off",
                    doze_names::ENV_ZONE
                ))
            } else if let Some(why) = cannot(r, kind) {
                Came::Skipped(why)
            } else if !planned {
                if fine(kind, r, m, stack) {
                    Came::AlreadyFine
                } else {
                    Came::Skipped("doze cannot set it up on this system".into())
                }
            } else if !ran {
                Came::Skipped("nothing ran".into())
            } else if fine(kind, r, m, stack) {
                Came::Fixed
            } else {
                Came::Failed(format!(
                    "still not in place: {}",
                    next_step(kind, m.setup.by)
                ))
            };
            Item { part, came }
        })
        .collect()
}

/// What the repair said it cannot do that belongs to `kind`.
fn cannot(r: &Repair, kind: Kind) -> Option<String> {
    let key = match kind {
        Kind::Names => "the .doze names",
        Kind::Https | Kind::Domains => "the certificate authority",
        Kind::Forget => return r.unread.as_ref().map(ToString::to_string),
        Kind::Link => return None,
    };
    r.cannot.iter().find(|c| c.starts_with(key)).cloned()
}

/// The one next step when a part is still missing after the run.
fn next_step(kind: Kind, by: By) -> &'static str {
    match kind {
        Kind::Names if by == By::Containers => "dzc doctor says which piece, and tries again",
        Kind::Names => "doze doctor says which piece, and doze doctor --fix tries again",
        Kind::Https => {
            "open Keychain Access › System, find the doze certificate and set Trust to Always Trust"
        }
        Kind::Domains => "doze trust --check says which route, and doze trust tries again",
        Kind::Forget => "Keychain Access › System can delete the certificate doze doctor -v names",
        Kind::Link => "link it by hand: sudo ln -sf <the app's doze> /usr/local/bin/doze",
    }
}
