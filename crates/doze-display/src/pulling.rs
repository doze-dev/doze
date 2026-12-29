//! The image a container waits for, while it is fetched. It takes as long as the line needs, so it is said as what goes
//! on, and since when; how far it is is the daemon's to say. What else a start is at that can take long (a command of its
//! own, a download) is said in the same places.

use std::time::SystemTime;

use crate::format::ago_nanos;
use crate::gotime;
use crate::look::{awake_now, troubled};
use crate::model::{Instance, Snapshot};

/// An image on its way, or what else a start is at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pulling {
    /// How far it is: `pulling redis:8 · 2 of 6 layers`.
    pub said: String,
    /// Since when.
    pub since: Option<SystemTime>,
}

/// `pulling redis:8 · 2 of 6 layers · 4m`; `None` for one that has its image, runs on an older one, or is not to run, and for a start that failed.
pub(crate) fn pulling(v: &Instance, now: SystemTime) -> Option<String> {
    Some(waited_for(v)?.so_far(now))
}

/// The image that `v` cannot run without: one that is awake runs on the image it has, and no start waits for one that is
/// not to run.
fn waited_for(v: &Instance) -> Option<&Pulling> {
    let waits = !(v.disabled || v.paused || awake_now(v) || troubled(v));
    v.pulling.as_ref().or(v.doing.as_ref()).filter(|_| waits)
}

/// The image that a start of `name` waits for, or what else it is at: its own, or that of something it needs. An empty `name` is all of them.
#[must_use]
pub fn waits_for_image<'a>(snap: &'a Snapshot, name: &str) -> Option<&'a Pulling> {
    let mut seen: Vec<&str> = Vec::new();
    let mut next: Vec<&str> = match name {
        "" => snap.instances.iter().map(|v| v.name.as_str()).collect(),
        one => vec![one],
    };
    while let Some(name) = next.pop() {
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let Some(v) = snap.instances.iter().find(|v| v.name == name) else {
            continue;
        };
        if let Some(p) = waited_for(v) {
            return Some(p);
        }
        next.extend(v.needs.iter().map(String::as_str));
    }
    None
}

impl Pulling {
    /// Whether it is on its way over the line, and whoever fetches it gives up one that stands still. Of a command, or a pipe
    /// that nobody writes to, nobody can say that it goes on.
    #[must_use]
    pub fn comes(&self) -> bool {
        !(self.said.starts_with("running ") || self.said.starts_with("waiting "))
    }

    /// As it is said to who waits for it: with how long it has been, for what does not say how far it is.
    #[must_use]
    pub fn so_far(&self, now: SystemTime) -> String {
        match self.since {
            Some(_) => format!(
                "{} · {}",
                self.said,
                ago_nanos(gotime::since(now, self.since))
            ),
            None => self.said.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::State;
    use std::time::{Duration, UNIX_EPOCH};

    fn db(state: &str) -> Instance {
        Instance {
            name: "db".into(),
            kind: crate::Kind::Container,
            state: State::parse(state),
            pulling: Some(Pulling {
                said: "pulling redis:8 · 2 of 6 layers".into(),
                since: Some(UNIX_EPOCH),
            }),
            ..Instance::default()
        }
    }

    #[test]
    fn an_image_on_its_way_is_what_a_start_is_down_to() {
        let now = UNIX_EPOCH + Duration::from_secs(250);
        let said = "pulling redis:8 · 2 of 6 layers · 4m";
        let snap = Snapshot::default();
        let mut shared = db("booting");
        shared.shared = Some("redis-8".into());
        for v in [db("booting"), db("reaped"), shared] {
            assert_eq!(crate::because(&v, &snap, now), said);
            assert_eq!(crate::note(&v, Duration::ZERO, now).text, said);
            assert!(crate::what(&v, &snap, now).ends_with(said));
        }
        // It runs, and the next one's image comes; or nobody waits for it.
        let mut off = db("reaped");
        off.disabled = true;
        for v in [db("active"), off] {
            assert!(!crate::because(&v, &snap, now).contains("pulling"));
        }
    }

    #[test]
    fn a_start_waits_for_the_image_of_what_it_needs() {
        let one = |name: &str, needs: &[&str]| Instance {
            name: name.into(),
            needs: needs.iter().map(|n| (*n).to_owned()).collect(),
            ..Instance::default()
        };
        let snap = Snapshot {
            instances: vec![
                one("web", &["api", "gone"]),
                one("api", &["db", "web"]),
                one("mail", &[]),
                db("booting"),
            ],
            ..Snapshot::default()
        };
        for (name, waits) in [
            ("db", true),
            ("api", true),
            ("web", true),
            ("", true),
            ("mail", false),
        ] {
            assert_eq!(waits_for_image(&snap, name).is_some(), waits, "{name}");
        }
    }

    /// It runs on, and its next image comes: a start of what uses it is a start, and its time counts.
    #[test]
    fn no_start_waits_for_the_next_image_of_what_is_awake() {
        let api = Instance {
            name: "api".into(),
            needs: vec!["db".into()],
            state: State::parse("booting"),
            ..Instance::default()
        };
        let snap = Snapshot {
            instances: vec![api, db("active")],
            ..Snapshot::default()
        };
        for name in ["", "api", "db"] {
            assert_eq!(waits_for_image(&snap, name), None, "{name:?}");
        }
    }
}
