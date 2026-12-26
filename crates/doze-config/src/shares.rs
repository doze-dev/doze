//! What a load asks about a container that projects share (`shared = true`, docs/port/containers/stack-block.md): where
//! this project reaches it. Only the daemon that runs it knows, so the loader asks through [`Shares`], as it asks
//! [`crate::Modules`] about a module. The shape pass asks nobody.

use crate::shared_settings::{SharedContainer, valid_name};
use std::collections::BTreeMap;

/// The project that asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Who<'a> {
    /// Its stack's name, as a DNS label.
    pub stack: &'a str,
    /// Its folder, absolute.
    pub dir: &'a str,
    /// Whether its names are on: with names off it is given the loopback address.
    pub names: bool,
}

/// The block that names the shared container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Named<'a> {
    pub block: &'a str,
    /// The block's own name in its stack, `db.shop.doze`; empty when it can have none.
    pub host: &'a str,
}

/// What a project is told of a shared container it asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Nobody was asked: the loader takes the address it would have.
    Nobody,
    /// It is there, with these settings.
    Ready(Joined),
    /// Other projects use it with other settings.
    Differs(Differs),
    /// It cannot be had now; why, as a sentence.
    NotAvailable(String),
}

/// A shared container a project may use.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Joined {
    /// `host:port`; empty when it has no port.
    pub address: String,
    /// `host:port` of each of its other ports, by name.
    pub ports: BTreeMap<String, String>,
    /// Which data it holds: another word once it starts with none.
    pub data: String,
}

/// Why a project cannot have a shared container as it asks for it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Differs {
    /// The other projects that use it.
    pub projects: Vec<String>,
    /// The settings that are not the same, by name ([`crate::SharedSettings::differs`]).
    pub settings: Vec<String>,
    /// Of those projects, the ones that have no doze.hcl to look into, a sentence each.
    pub unwritten: Vec<String>,
    /// The volumes it would lose sight of with these settings ([`crate::unseen`]).
    pub unseen: Vec<crate::Unseen>,
}

impl Differs {
    /// The refusal, for the shared container `name`.
    #[must_use]
    pub fn sentence(&self, name: &str) -> String {
        let differ = match self.settings.as_slice() {
            [one] => format!("{one} differs"),
            many => format!("{} differ", listed(many)),
        };
        let uses = if self.projects.len() == 1 {
            "uses"
        } else {
            "use"
        };
        let said = format!(
            "{} {uses} the shared container \"{name}\" with other settings: {differ}",
            listed(&self.projects)
        );
        std::iter::once(said)
            .chain(self.unwritten.iter().cloned())
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// What the change costs, whoever agrees to it.
    #[must_use]
    pub fn costs(&self) -> String {
        crate::unseen::costs(&self.unseen)
    }

    /// Both ways out of it, for the project `stack` that asks for `name`: the name it is given to write is its own,
    /// never the one that clashes.
    #[must_use]
    pub fn fix(&self, name: &str, stack: &str) -> String {
        let without = self.without_change(name, stack);
        if self.nowhere_written() {
            return format!("`doze up --change-shared` gives it these settings, or {without}");
        }
        without
    }

    /// The ways out of it that leave the shared container as it is.
    #[must_use]
    pub fn without_change(&self, name: &str, stack: &str) -> String {
        let own = format!(
            "give this one a name of its own, as in shared_name = {:?}",
            own_name(name, stack)
        );
        match self.projects.as_slice() {
            _ if self.nowhere_written() => own,
            [one] => format!("write the settings as {one} has them, or {own}"),
            _ => format!("write the settings as they have them, or {own}"),
        }
    }

    /// Whether none of those projects has a doze.hcl to look the settings up in.
    fn nowhere_written(&self) -> bool {
        self.unwritten.len() == self.projects.len()
    }
}

/// A name for `stack`'s own container in place of the shared `name`: `shop-postgres-18`, or `<name>` when the two make
/// none.
fn own_name(name: &str, stack: &str) -> String {
    let own = format!("{stack}-{name}").to_lowercase();
    if valid_name(&own) {
        own
    } else {
        "<name>".to_owned()
    }
}

/// `a`, `a and b`, `a, b and c`.
pub(crate) fn listed(all: &[String]) -> String {
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => all.concat(),
    }
}

/// Who answers for the containers projects share.
pub trait Shares: Send + Sync {
    /// Asks for `shared`, by its name and its settings, for the block `named` of the project `who`.
    fn join(&self, who: Who<'_>, named: Named<'_>, shared: &SharedContainer) -> Answer;
}

/// Nobody to ask: a load that only checks the file (`doze lint`), and tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoShares;

impl Shares for NoShares {
    fn join(&self, _who: Who<'_>, _named: Named<'_>, _shared: &SharedContainer) -> Answer {
        Answer::Nobody
    }
}
