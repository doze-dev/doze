//! A container several stacks share, as one of them says it: the mark, what this stack's own part is at, and the few
//! words beside the state. The state itself is the container's, folded in once (`doze_control::shared::said`).

use std::time::SystemTime;

use crate::format::plural;
use crate::look::{Look, look};
use crate::model::{Instance, Snapshot, State};

/// The word of the mark beside a shared container's name.
pub const SHARED_MARK: &str = "shared";

/// What a shared container is to the stack that lists it (`Instance::shared`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shared {
    /// The image, as doze.hcl names it: which container it is.
    pub image: String,
    /// The stack that lists it, whose part `part` is.
    pub stack: String,
    /// What this stack's own part is at.
    pub part: Part,
}

/// One stack's part of a shared container: its database, user and password there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Part {
    /// Made; the stack's apps can sign in.
    Made,
    /// Not made yet: the container's next start makes it.
    #[default]
    Waiting,
    /// The last command to make it failed.
    Failed,
    /// Its data is being deleted, then it is made again.
    Resetting,
}

/// The look of a shared container: the container's own, except while this stack's part is reset or its setup failed,
/// and while doze's process for it is away (nobody knows its state then, so none is said).
pub(crate) fn look_of(v: &Instance, s: &Shared) -> Option<Look> {
    match (&v.state, s.part) {
        (State::Other(w), _) if w == SHARED_MARK => Some(Look::Restarting),
        (State::Crashing | State::Failed | State::Error | State::Booting, _) => None,
        (_, Part::Resetting) => Some(Look::BeingReset),
        (_, Part::Failed) => Some(Look::SetupFailed),
        _ => None,
    }
}

/// What stands beside the word. Connections are every stack's: doze cannot tell which one a connection is from.
pub(crate) fn because(v: &Instance, s: &Shared, snap: &Snapshot, now: SystemTime) -> String {
    const NOT_MADE: &str = "your part is not made yet";
    let waiting = s.part == Part::Waiting;
    match look(v) {
        Look::Paused => "enabled = false in doze.hcl".to_owned(),
        Look::Restarting => "doze is bringing it back".to_owned(),
        Look::Off => "turned off in Containers".to_owned(),
        Look::SetupFailed => "doze why says why".to_owned(),
        Look::BeingReset if s.stack.is_empty() => "this stack’s part only".to_owned(),
        Look::BeingReset => format!("{}’s part only", s.stack),
        Look::Failed | Look::Crashing => "its log says why".to_owned(),
        Look::Waking => crate::addr::port_of(&v.address).map_or_else(
            || "starting".to_owned(),
            |port| format!("{port} does not listen yet"),
        ),
        Look::Awake | Look::Dozing | Look::Asleep if waiting => NOT_MADE.to_owned(),
        Look::Awake => match crate::reach::connections(v) {
            0 => "no connection right now".to_owned(),
            n => format!("{n} connection{}, all stacks", plural(u64::from(n))),
        },
        Look::Dozing => {
            crate::words::hint(v, snap, now).unwrap_or_else(|| "quiet; sleeps soon".to_owned())
        }
        _ => "wakes on a connection".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Holder, Kind};
    use crate::{switch_on, tally, troubled};
    use std::time::{Duration, UNIX_EPOCH};

    fn db(state: &str, part: Part) -> Instance {
        Instance {
            name: "db".into(),
            kind: Kind::Container,
            state: State::parse(state),
            address: "postgres-18.shared.doze:5432".into(),
            idle_after: Duration::from_secs(120),
            shared: Some(Shared {
                image: "postgres:18".into(),
                stack: "shop".into(),
                part,
            }),
            ..Instance::default()
        }
    }

    fn says(v: &Instance) -> String {
        let now = UNIX_EPOCH + Duration::from_secs(1000);
        let snap = Snapshot::default();
        format!("{} · {}", look(v).word(), crate::because(v, &snap, now))
    }

    /// The approved tiles, word for word.
    #[test]
    fn a_shared_container_says_the_words_of_the_approved_tiles() {
        let mut awake = db("active", Part::Made);
        awake.holders = vec![Holder::Connections(12)];
        let mut dozing = db("idle", Part::Made);
        dozing.idle_since = Some(UNIX_EPOCH + Duration::from_secs(960));
        let mut off = db("reaped", Part::Made);
        off.disabled = true;
        let table = [
            (awake, "awake · 12 connections, all stacks"),
            (dozing, "dozing · sleeps in 1:20"),
            (db("reaped", Part::Made), "asleep · wakes on a connection"),
            (
                db("booting", Part::Made),
                "waking · 5432 does not listen yet",
            ),
            (
                db("reaped", Part::Waiting),
                "asleep · your part is not made yet",
            ),
            (
                db("active", Part::Waiting),
                "awake · your part is not made yet",
            ),
            (
                db("reaped", Part::Failed),
                "setup failed · doze why says why",
            ),
            (
                db("active", Part::Failed),
                "setup failed · doze why says why",
            ),
            (
                db("active", Part::Resetting),
                "being reset · shop’s part only",
            ),
            (off, "off · turned off in Containers"),
            (
                db("shared", Part::Waiting),
                "restarting · doze is bringing it back",
            ),
            (db("failed", Part::Made), "failed · its log says why"),
            (db("crashing", Part::Failed), "crashing · its log says why"),
        ];
        for (v, want) in table {
            assert_eq!(says(&v), want);
        }
    }

    /// It has no switch, no memory and no count here: it is not this stack's.
    #[test]
    fn it_counts_in_no_figure_of_the_stack() {
        let mut v = db("active", Part::Made);
        v.ram = 64 << 20;
        v.holders = vec![Holder::Connections(12)];
        assert!(!switch_on(&v));
        assert_eq!(crate::mem(&v), "");
        let t = tally([&v]);
        assert_eq!(
            (t.shared, t.awake, t.ram, t.conns, t.trouble),
            (1, 0, 0, 0, 0)
        );
        assert!(troubled(&db("failed", Part::Made)));
        assert!(
            troubled(&db("active", Part::Failed)),
            "only this stack's part"
        );
        assert!(!troubled(&db("shared", Part::Waiting)));
    }
}
