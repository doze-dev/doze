//! A container's `.doze` name: the one it holds, and those a label asked for that it was refused. How the name is
//! said with its port is [`crate::address`]'s.

use crate::invocation::Invocation;
use crate::{Container, Here};

/// The containers engine's zone: a container's own name is under it.
pub const ZONE: &str = "containers.doze";

/// The `.doze` name the engine gives a container named `name`: `happy_kare` is `happy-kare.containers.doze`.
#[must_use]
pub fn own(name: &str) -> String {
    format!("{}.{ZONE}", name.to_ascii_lowercase().replace('_', "-"))
}

/// The name it is reached by: the first it holds (its own, then its label's), else the one the engine reported.
#[must_use]
pub fn name_of(c: &Container) -> Option<&str> {
    c.names
        .iter()
        .find(|n| n.refused.is_none())
        .map(|n| n.host.as_str())
        .or(c.hostname.as_deref())
}

/// Said beside a web address that carries its port, or cannot, because nothing holds the front door.
pub const NO_FRONT_DOOR: &str = "no doze program holds the front door here (its network helper, the Doze app, or a stack that is up), so the name needs its port";

/// Said beside a `localhost` address of a container whose name reaches nothing on this machine.
pub const NOT_HERE: &str = ".doze names do not work on this machine";

/// The same of one whose name was given before names worked here ([`crate::Told::at_localhost`]).
pub const STARTED_BEFORE: &str =
    "started before names worked on this machine: its name works once it is started again";

/// The command that says why names do not work here and puts it right, as this program's person types it.
#[must_use]
pub fn turn_on(inv: &Invocation) -> &'static str {
    if inv.standalone() {
        "dzc doctor"
    } else {
        "doze doctor --fix"
    }
}

/// Said once under a list of `localhost` addresses: why they are not names, and what turns names on.
#[must_use]
pub fn not_here(inv: &Invocation) -> String {
    format!(
        "{NOT_HERE} yet, so localhost ports are shown: {} turns them on",
        turn_on(inv)
    )
}

/// The name `c` is reached by from this machine: the one it holds, when names work here.
#[must_use]
pub fn usable(c: &Container, here: Here) -> Option<&str> {
    name_of(c).filter(|_| here.named() && !c.told.at_localhost)
}

/// Said when nothing on this machine reaches a container: it has no .doze name that works here, and publishes no port
/// of its own.
#[must_use]
pub fn nothing_to_open(c: &Container, here: Here, inv: &Invocation) -> String {
    let name = &c.name;
    match name_of(c) {
        Some(host) if here.named() && c.told.at_localhost => format!(
            "{name} publishes no port, and was started before names worked on this machine: {host} works once it is \
             started again"
        ),
        Some(host) if !here.named() => format!(
            "{name} publishes no port, and its name {host} does not work on this machine ({} turns names on; or \
             publish a port with -p)",
            turn_on(inv)
        ),
        _ => format!(
            "{name} has no .doze name and publishes no port: nothing on this machine reaches it (publish one with -p)"
        ),
    }
}

/// Said when an address was put on the clipboard.
#[must_use]
pub fn copied(url: &str) -> String {
    format!("copied {url}")
}

/// What is said when only the terminal could be asked, which may ignore it without a word.
#[must_use]
pub fn asked_to_copy(url: &str) -> String {
    format!("asked the terminal to copy {url}")
}

/// One address in the listing of every name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// What is typed or opened: `http://web.containers.doze`, `db.containers.doze:5432`.
    pub address: String,
    /// A browser opens it.
    pub web: bool,
    /// The container's name.
    pub container: String,
    /// Its state in a word (`running`, `asleep`), and whether that is good, quiet or bad.
    pub state: (&'static str, crate::text::Mark),
    /// What a connection does when it is not awake: `wakes it`; empty while it runs.
    pub on_connect: &'static str,
}

/// Every address the containers answer at, a container's first address first, in the order the list shows them.
/// A stopped container has none: nothing answers until it is started. `here`: how far a name gets
/// on this machine.
#[must_use]
pub fn listing(all: &[Container], here: Here) -> Vec<Listed> {
    use doze_containers_proto::control::ContainerPhase;
    all.iter()
        .filter(|c| !matches!(c.phase, ContainerPhase::Created | ContainerPhase::Exited))
        .filter_map(|c| crate::address::of(c, here).map(|a| (c, a)))
        .flat_map(|(c, a)| {
            let asleep = matches!(c.phase, ContainerPhase::Asleep | ContainerPhase::Dozing);
            let state = (crate::container::state(c), crate::container::mark(c));
            let first = Listed {
                address: a.copy.clone(),
                web: a.web,
                container: c.name.clone(),
                state,
                on_connect: if asleep { "a connection wakes it" } else { "" },
            };
            let rest = a.more.into_iter().map({
                let first = first.clone();
                move |address| Listed {
                    address,
                    web: false,
                    ..first.clone()
                }
            });
            std::iter::once(first).chain(rest).collect::<Vec<_>>()
        })
        .collect()
}

/// Said under an empty listing.
pub const NONE_LISTED: &str =
    "No container answers at a name: none that is awake or asleep publishes a port.";

/// The names a label asked for that it does not have, each with why: `api.shop.doze: a label may name only …`.
#[must_use]
pub fn refused(c: &Container) -> Vec<String> {
    c.names.iter().filter_map(|n| n.refused.clone()).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::container::tests::container;
    use doze_containers_proto::control::{ContainerPhase, NameView};

    fn named(host: &str, https: bool) -> NameView {
        NameView {
            host: host.into(),
            port: Some(if https { 8443 } else { 80 }),
            https,
            ..NameView::default()
        }
    }

    #[test]
    fn a_refused_name_is_never_the_address_and_says_why() {
        let mut c = container("web", ContainerPhase::Running);
        c.names = vec![
            NameView {
                host: "api.shop.doze".into(),
                port: None,
                https: false,
                ports: Vec::new(),
                refused: Some("api.shop.doze: a label may name only …".into()),
            },
            named("web.containers.doze", false),
        ];
        assert_eq!(name_of(&c), Some("web.containers.doze"));
        assert_eq!(refused(&c).len(), 1);
        assert!(
            nothing_to_open(&c, Here::Fronted, &Invocation::dzc()).contains("has no .doze name")
        );
        let off = nothing_to_open(&c, Here::Off, &Invocation::dzc());
        assert!(
            off.contains("web.containers.doze does not work on this machine")
                && off.contains("dzc doctor")
                && off.contains("-p"),
            "{off}"
        );
    }
}
