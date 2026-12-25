//! What a load asks about a container that projects share (`shared = true`, docs/port/containers/stack-block.md): where
//! this project reaches it. Only the daemon that runs it knows, so the loader asks through [`Shares`], as it asks
//! [`crate::Modules`] about a module. The shape pass asks nobody.

use crate::shared_settings::{SharedContainer, valid_name};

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
        format!(
            "{} {uses} the shared container \"{name}\" with other settings: {differ}",
            listed(&self.projects)
        )
    }

    /// Both ways out of it, for the project `stack` that asks for `name`: the name it is given to write is its own,
    /// never the one that clashes.
    #[must_use]
    pub fn fix(&self, name: &str, stack: &str) -> String {
        let theirs = match self.projects.as_slice() {
            [one] => format!("as {one} has them"),
            _ => "as they have them".to_owned(),
        };
        format!(
            "write the settings {theirs}, or give this one a name of its own, as in shared_name = {:?}",
            own_name(name, stack)
        )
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
fn listed(all: &[String]) -> String {
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => all.concat(),
    }
}

/// Who answers for the containers projects share.
pub trait Shares: Send + Sync {
    /// Asks for `shared`, by its name and its settings, for the project `who`.
    fn join(&self, who: Who<'_>, shared: &SharedContainer) -> Answer;
}

/// Nobody to ask: a load that only checks the file (`doze lint`), and tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoShares;

impl Shares for NoShares {
    fn join(&self, _who: Who<'_>, _shared: &SharedContainer) -> Answer {
        Answer::Nobody
    }
}
