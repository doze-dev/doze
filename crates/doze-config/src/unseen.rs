//! The volumes that a container loses sight of when it is made again with other settings: they stay in the engine, with
//! what is in them, and the new container starts without it. One set of words for the CLI, the daemon and the app, with
//! what to write to have them back.

/// A volume of the container that is there now, which the one of the new settings does not mount.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unseen {
    /// The engine's name of it.
    pub volume: String,
    /// The block's name of it; empty for one that only the image asked for.
    pub name: String,
    /// Where the container has it.
    pub path: String,
}

impl Unseen {
    /// It, as doze.hcl has it.
    fn said(&self) -> String {
        match self.name.as_str() {
            "" => format!("its unnamed volume at {}", self.path),
            name => format!("volume {name:?}"),
        }
    }

    /// What to write.
    fn back(&self) -> String {
        match self.name.as_str() {
            "" => format!("mount nothing at {}", self.path),
            name => format!("write volume {name:?} {{ path = {:?} }}", self.path),
        }
    }
}

/// What every sentence of a volume that is not used any more has.
const STARTS: &str = "starts without what is in ";

/// Whether `line`, a warning of `doze up`, is of data that a container starts without ([`without`]).
#[must_use]
pub fn is_said_in(line: &str) -> bool {
    line.contains(STARTS)
}

/// `it starts without …`; empty when there is none.
#[must_use]
pub fn starts_without(all: &[Unseen]) -> String {
    if all.is_empty() {
        return String::new();
    }
    let said: Vec<String> = all.iter().map(Unseen::said).collect();
    let (stays, is) = match all {
        [_] => ("stays", "is"),
        _ => ("stay", "are"),
    };
    format!("{STARTS}{}, which {stays} and {is} not used", listed(&said))
}

/// What to write to have them back.
#[must_use]
pub fn to_have_back(all: &[Unseen]) -> String {
    let back: Vec<String> = all.iter().map(Unseen::back).collect();
    let it = if all.len() == 1 { "it" } else { "them" };
    format!("to have {it} back, {}", listed(&back))
}

/// The whole of it, for the container that `what` names; empty when it loses sight of nothing.
#[must_use]
pub fn without(what: &str, all: &[Unseen]) -> String {
    match starts_without(all) {
        none if none.is_empty() => none,
        said => format!("{what} {said}; {}", to_have_back(all)),
    }
}

/// What a change costs a container that others use too, whatever its settings.
#[must_use]
pub fn costs(all: &[Unseen]) -> String {
    match starts_without(all) {
        none if none.is_empty() => {
            "it is made again and keeps its volumes; what was written in it outside them is deleted"
                .into()
        }
        said => format!(
            "it is made again and {said}; what was written in it outside its volumes is deleted"
        ),
    }
}

fn listed(all: &[String]) -> String {
    crate::shares::listed(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_is_missing_that_it_stays_and_how_to_have_it_back() {
        let data = Unseen {
            volume: "shared.db.data".into(),
            name: "data".into(),
            path: "/data".into(),
        };
        let unnamed = Unseen {
            volume: "a11a".into(),
            path: "/var/lib/db".into(),
            ..Unseen::default()
        };
        assert_eq!(
            without("container \"db\"", std::slice::from_ref(&data)),
            "container \"db\" starts without what is in volume \"data\", which stays and is not used; to have it back, write volume \"data\" { path = \"/data\" }"
        );
        let both = [data, unnamed];
        assert_eq!(
            without("db", &both),
            "db starts without what is in volume \"data\" and its unnamed volume at /var/lib/db, which stay and are not used; to have them back, write volume \"data\" { path = \"/data\" } and mount nothing at /var/lib/db"
        );
        assert!(!costs(&both).contains("keeps its volumes"));
        assert!(costs(&[]).contains("keeps its volumes"));
        assert_eq!(without("db", &[]), "");
        assert!(is_said_in(&without("db", &both)) && !is_said_in(&costs(&[])));
    }
}
