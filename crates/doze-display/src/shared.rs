//! A container several stacks share, as one of them says it: the mark, and the few words beside the state. The state
//! itself is the container's, folded in once (`doze_control::shared::said`).

use std::time::SystemTime;

use crate::format::plural;
use crate::look::{Look, look};
use crate::model::{Instance, Snapshot, State};

/// The word of the mark beside a shared container's name.
pub const SHARED_MARK: &str = "shared";

/// The state of a shared container that this stack was started without; its error says why.
pub const REFUSED: &str = "refused";

/// The state of a shared container while doze's daemon for them is stopped and a stack that uses it runs.
pub const STOPPED: &str = "stopped";

/// The daemon's word for a container's state while the containers engine does not say it, or after a crash of that daemon.
pub const UNKNOWN: &str = "unknown";

/// The look of a shared container where it is not the container's own state: doze's process for it is on its way back
/// (nobody knows its state then, so none is said) or was stopped, this stack was started without it, or its data is new and stacks are still to stop the apps that used the old.
pub(crate) fn look_of(v: &Instance) -> Option<Look> {
    v.shared.as_ref()?;
    match &v.state {
        State::Other(w) if w == SHARED_MARK => Some(Look::Restarting),
        State::Other(w) if w == STOPPED => Some(Look::Stopped),
        State::Other(w) if w == REFUSED => Some(Look::Refused),
        State::Other(w) if w == UNKNOWN => Some(Look::Unknown),
        State::Crashing | State::Failed | State::Error => None,
        _ => (!v.waits_for.is_empty()).then_some(Look::Waiting),
    }
}

/// `shared as postgres-18`: which one it is, beside a name of this stack's own, so that nobody takes it for another server.
#[must_use]
pub fn shared_as(v: &Instance) -> Option<String> {
    v.shared.as_ref().map(|name| format!("shared as {name}"))
}

/// `for market to stop its apps`.
fn waits(v: &Instance) -> String {
    match v.waits_for.as_slice() {
        [one] => format!("for {one} to stop its apps"),
        [init @ .., last] => format!("for {} and {last} to stop their apps", init.join(", ")),
        [] => String::new(),
    }
}

/// What its daemon says went wrong, without the start of the sentence that says it is not available: what stands beside
/// it says that much.
#[must_use]
pub fn shared_error(v: &Instance) -> &str {
    let why = crate::first_line(&v.last_error);
    let name = v.shared.as_ref().unwrap_or(&v.name);
    why.strip_prefix("the shared container ")
        .and_then(|rest| rest.strip_prefix(name.as_str()))
        .and_then(|rest| rest.strip_prefix(" is not available: "))
        .unwrap_or(why)
}

/// Why it failed. One that never ran has no log, so nobody is sent to one.
fn failed(v: &Instance) -> String {
    match shared_error(v) {
        "" if v.absent => "not available".to_owned(),
        "" => "it did not say why".to_owned(),
        why => why.to_owned(),
    }
}

/// What stands beside the word. Connections are every stack's: doze cannot tell which one a connection is from.
pub(crate) fn because(v: &Instance, snap: &Snapshot, now: SystemTime) -> String {
    if let Some(image) = crate::pulling::pulling(v, now) {
        return image;
    }
    if let Some(text) = crate::first_start::said(v) {
        return text;
    }
    if let Some(text) = crate::first_start::cut_off(v) {
        return text.to_owned();
    }
    match look(v) {
        Look::Paused => "enabled = false in doze.hcl".to_owned(),
        Look::Restarting => "doze is bringing it back".to_owned(),
        Look::Stopped => "starts with the app that needs it".to_owned(),
        Look::Waiting => waits(v),
        Look::Refused => crate::first_line(&v.last_error).to_owned(),
        Look::Unknown => match crate::first_line(&v.last_error) {
            "" => "the containers engine does not say".to_owned(),
            why => why.to_owned(),
        },
        Look::Off => "turned off in Containers".to_owned(),
        Look::Failed | Look::Crashing => failed(v),
        Look::Waking => crate::addr::port_of(&v.address).map_or_else(
            || "starting".to_owned(),
            |port| format!("{port} does not listen yet"),
        ),
        Look::Awake => match crate::reach::connections(v) {
            0 => "no connection right now".to_owned(),
            n => format!("{n} connection{}, all stacks", plural(u64::from(n))),
        },
        Look::Dozing => match v.holders.iter().find_map(crate::note::session) {
            Some(used) => used.to_owned(),
            None => {
                crate::words::hint(v, snap, now).unwrap_or_else(|| "quiet; sleeps soon".to_owned())
            }
        },
        _ if v.unserved => "starts with the next project that uses it".to_owned(),
        _ => "wakes on a connection".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Holder, Kind};
    use crate::{switch_on, tally, troubled};
    use std::time::{Duration, UNIX_EPOCH};

    fn db(state: &str) -> Instance {
        Instance {
            name: "db".into(),
            kind: Kind::Container,
            state: State::parse(state),
            address: "postgres-18.shared.doze:5432".into(),
            idle_after: Duration::from_secs(120),
            shared: Some("postgres-18".into()),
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
        let mut awake = db("active");
        awake.holders = vec![Holder::Connections(12)];
        let mut dozing = db("idle");
        dozing.idle_since = Some(UNIX_EPOCH + Duration::from_secs(960));
        let mut used = dozing.clone();
        used.holders = vec![Holder::Session("a terminal is attached to it".into())];
        let mut off = db("reaped");
        off.disabled = true;
        let (mut one, mut two) = (db("booting"), db("active"));
        one.waits_for = vec!["market".into()];
        two.waits_for = vec!["market".into(), "shop".into()];
        let mut absent = db("failed");
        absent.absent = true;
        let mut crashed = db("unknown");
        crashed.last_error = "its daemon ended".into();
        let mut unserved = db("reaped");
        unserved.unserved = true;
        let mut held = db("failed");
        held.last_error = "its port 5432 is held by nginx (pid 7)\nbind: in use".into();
        let table = [
            (awake, "awake · 12 connections, all stacks"),
            (dozing, "dozing · sleeps in 1:20"),
            (used, "dozing · a terminal is attached to it"),
            (db("reaped"), "asleep · wakes on a connection"),
            (
                unserved,
                "asleep · starts with the next project that uses it",
            ),
            (db("booting"), "waking · 5432 does not listen yet"),
            (one, "waiting · for market to stop its apps"),
            (two, "waiting · for market and shop to stop their apps"),
            (off, "off · turned off in Containers"),
            (db("shared"), "restarting · doze is bringing it back"),
            (db("stopped"), "stopped · starts with the app that needs it"),
            (db("failed"), "failed · it did not say why"),
            (absent, "failed · not available"),
            (held, "failed · its port 5432 is held by nginx (pid 7)"),
            (
                db("unknown"),
                "unknown · the containers engine does not say",
            ),
            (crashed, "unknown · its daemon ended"),
            (db("crashing"), "crashing · it did not say why"),
        ];
        for (v, want) in table {
            assert_eq!(says(&v), want);
        }
    }

    /// It has no switch, no memory and no count here: it is not this stack's.
    #[test]
    fn it_counts_in_no_figure_of_the_stack() {
        let mut v = db("active");
        v.ram = 64 << 20;
        v.holders = vec![Holder::Connections(12)];
        assert!(!switch_on(&v));
        assert_eq!(crate::mem(&v), "");
        let t = tally([&v]);
        assert_eq!(
            (t.shared, t.awake, t.ram, t.conns, t.trouble),
            (1, 0, 0, 0, 0)
        );
        assert!(troubled(&db("failed")) && troubled(&db("refused")));
        assert!(!troubled(&db("active")));
        assert!(!troubled(&db("shared")));
    }
}
