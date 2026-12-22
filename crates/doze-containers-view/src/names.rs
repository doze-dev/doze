//! A container's `.doze` name: the one it holds, and those a label asked for that it was refused. How the name is
//! said with its port is [`crate::address`]'s.

use doze_containers_proto::control::ContainerView;

/// The containers engine's zone: a container's own name is under it.
pub const ZONE: &str = "containers.doze";

/// The `.doze` name the engine gives a container named `name`: `happy_kare` is `happy-kare.containers.doze`.
#[must_use]
pub fn own(name: &str) -> String {
    format!("{}.{ZONE}", name.to_ascii_lowercase().replace('_', "-"))
}

/// The name it is reached by: the first it holds (its own, then its label's), else the one the engine reported.
#[must_use]
pub fn name_of(c: &ContainerView) -> Option<&str> {
    c.names
        .iter()
        .find(|n| n.refused.is_none())
        .map(|n| n.host.as_str())
        .or(c.hostname.as_deref())
}

/// Said beside a web address that carries its port, or cannot, because nothing holds the front door.
pub const NO_FRONT_DOOR: &str = "no doze program holds the front door here (the Doze app, or a stack that is up), so the name needs its port";

/// Said when nothing on this machine reaches a container: it has no .doze name and publishes no port of its own.
#[must_use]
pub fn nothing_to_open(name: &str) -> String {
    format!(
        "{name} has no .doze name and publishes no port: nothing on this machine reaches it (publish one with -p)"
    )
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
/// A stopped container has none: nothing answers until it is started. `fronted`: a doze program holds the front
/// door here.
#[must_use]
pub fn listing(all: &[ContainerView], fronted: bool) -> Vec<Listed> {
    use doze_containers_proto::control::ContainerPhase;
    all.iter()
        .filter(|c| !matches!(c.phase, ContainerPhase::Created | ContainerPhase::Exited))
        .filter_map(|c| crate::address::of(c, fronted).map(|a| (c, a)))
        .flat_map(|(c, a)| {
            let asleep = matches!(c.phase, ContainerPhase::Asleep | ContainerPhase::Dozing);
            let state = (
                crate::container::state_word(c.phase),
                crate::container::mark(c),
            );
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
pub const NONE_LISTED: &str = "No container answers at a name: none is running or asleep.";

/// The names a label asked for that it does not have, each with why: `api.shop.doze: a label may name only …`.
#[must_use]
pub fn refused(c: &ContainerView) -> Vec<String> {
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
        assert!(nothing_to_open("web").contains("-p"));
    }
}
