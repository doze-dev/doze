//! Why an instance never sleeps on its own: the one place its three reasons are put into words. Put to sleep all the same
//! (`doze sleep`), it does not come back with the others: which those are is said here too.

use crate::model::{Instance, Kind, Snapshot};
use doze_order::Distinct;
use std::collections::BTreeSet;

/// All a row has room for.
pub const RUNS_ON: &str = "runs until stopped";

/// Why an instance never sleeps on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stays {
    /// `sleep = "never"`.
    Told,
    /// It has no port for a connection to wake it by.
    NoPort,
    /// It holds its port itself (`direct = true`, or a module doze does not sit in front of).
    OwnPort,
    /// It is one of these two, and wakes with the first use of the project, as it ran before a restart of the computer.
    FirstUse,
    /// A daemon that does not say.
    #[default]
    Unsaid,
}

impl Stays {
    /// The wire's word (`InstanceView::stays`).
    #[must_use]
    pub fn parse(s: &str) -> Stays {
        match s {
            "told" => Stays::Told,
            "no_port" => Stays::NoPort,
            "own_port" => Stays::OwnPort,
            "first_use" => Stays::FirstUse,
            _ => Stays::Unsaid,
        }
    }
}

/// `runs until stopped: doze.hcl says sleep = "never"`; `None` for one that sleeps.
#[must_use]
pub fn stays_up(v: &Instance) -> Option<String> {
    let why = match v.stays {
        _ if !v.always_on => return None,
        Stays::Told => "doze.hcl says sleep = \"never\"",
        Stays::NoPort => "it has no port, so no connection could wake it",
        Stays::OwnPort => "it holds its port itself, so doze could not wake it on a connection",
        Stays::FirstUse | Stays::Unsaid => "it never sleeps on its own",
    };
    Some(format!("{RUNS_ON}: {why}"))
}

/// What stays asleep while the rest of the stack wakes, in the snapshot's order: it is meant to run all the time (a worker
/// that takes its work from a queue), so nobody visits it, and nothing that a visit wakes needs it. A task runs when it is
/// told to, and what is switched off is woken by nothing: neither is in it.
#[must_use]
pub fn left_asleep(snap: &Snapshot) -> Vec<&str> {
    let can = |v: &&Instance| v.kind != Kind::Task && !v.disabled && !v.paused;
    let mut woken: BTreeSet<&str> = (snap.instances.iter().filter(can))
        .filter(|v| !v.always_on)
        .map(|v| v.name.as_str())
        .distinct();
    let mut next: Vec<&str> = woken.iter().copied().collect();
    while let Some(name) = next.pop() {
        let needs = snap.instances.iter().filter(|v| v.name == name);
        for n in needs.flat_map(|v| &v.needs) {
            if woken.insert(n) {
                next.push(n);
            }
        }
    }
    let all = snap.instances.iter().filter(can);
    all.map(|v| v.name.as_str())
        .filter(|n| !woken.contains(n))
        .collect()
}

/// Those of [`left_asleep`] that only `doze wake` wakes: a connection wakes one that has an address, and the first use of
/// the project one that ran before a restart.
#[must_use]
pub fn by_hand(snap: &Snapshot) -> Vec<&str> {
    let mut names = left_asleep(snap);
    names.retain(|n| {
        let v = snap.instances.iter().find(|v| v.name == *n);
        !v.is_some_and(|v| matches!(v.stays, Stays::Told | Stays::FirstUse))
    });
    names
}

/// What wakes with the first use of a project that came back after a restart. `None`: nothing waits for that.
#[must_use]
pub fn at_first_use(snap: &Snapshot) -> Option<String> {
    let waits = snap.instances.iter().filter(|v| v.stays == Stays::FirstUse);
    let names: Vec<&str> = waits.map(|v| v.name.as_str()).collect();
    let (wake, they) = match names.as_slice() {
        [] => return None,
        [_] => ("wakes", "it"),
        _ => ("wake", "they"),
    };
    Some(format!(
        "{} {wake} with the first use of the project, as {they} ran before the restart",
        names.join(", ")
    ))
}

/// What to do about `names`, which are [`by_hand`]. `None` for none.
#[must_use]
pub fn wake_by_hand(names: &[&str]) -> Option<String> {
    let (last, before) = names.split_last()?;
    let who = match before {
        [] => format!("{last} does not wake with the rest"),
        some => format!("{} and {last} do not wake with the rest", some.join(", ")),
    };
    Some(format!("{who}; to wake: doze wake {}", names.join(" ")))
}

/// What wakes `v`, one of [`left_asleep`].
pub(crate) fn woken_by(v: &Instance) -> String {
    match v.stays {
        Stays::NoPort | Stays::OwnPort => format!("no visit wakes it; doze wake {} does", v.name),
        Stays::Told | Stays::Unsaid => {
            format!("only a connection to it wakes it, or doze wake {}", v.name)
        }
        Stays::FirstUse => format!(
            "wakes with the first use of the project, as before the restart; doze wake {} does it now",
            v.name
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_nobody_visits_does_not_wake_with_the_rest() {
        let one = |name: &str, stays: &str, needs: &[&str]| Instance {
            name: name.into(),
            stays: Stays::parse(stays),
            always_on: !stays.is_empty(),
            needs: needs.iter().map(|n| (*n).to_owned()).collect(),
            ..Instance::default()
        };
        let mut off = one("off", "no_port", &[]);
        off.disabled = true;
        let mut task = one("build", "no_port", &[]);
        task.kind = Kind::Task;
        let snap = Snapshot {
            instances: vec![
                one("web", "", &["relay"]),
                one("relay", "no_port", &["queue"]),
                one("queue", "own_port", &[]),
                one("payments", "told", &["kafka"]),
                one("kafka", "", &[]),
                one("mailer", "no_port", &[]),
                off,
                task,
            ],
            ..Snapshot::default()
        };
        assert_eq!(left_asleep(&snap), ["payments", "mailer"]);
        // A connection wakes payments.
        assert_eq!(by_hand(&snap), ["mailer"]);
        assert_eq!(
            wake_by_hand(&["mailer", "jobs"]).unwrap(),
            "mailer and jobs do not wake with the rest; to wake: doze wake mailer jobs"
        );
        assert_eq!(at_first_use(&snap), None);
        let mut back = snap.clone();
        back.instances[5].stays = Stays::parse("first_use");
        assert_eq!(by_hand(&back), [""; 0]);
        assert_eq!(
            at_first_use(&back).unwrap(),
            "mailer wakes with the first use of the project, as it ran before the restart"
        );
        assert_eq!(wake_by_hand(&[]), None);
        let by = |n: usize| woken_by(&snap.instances[n]);
        assert_eq!(
            by(3),
            "only a connection to it wakes it, or doze wake payments"
        );
        assert_eq!(by(5), "no visit wakes it; doze wake mailer does");
    }

    #[test]
    fn each_reason_is_said_as_it_is() {
        let of = |word: &str, always_on| {
            stays_up(&Instance {
                always_on,
                stays: Stays::parse(word),
                ..Instance::default()
            })
        };
        for (word, says) in [
            ("told", "doze.hcl says sleep = \"never\""),
            ("no_port", "no port"),
            ("own_port", "holds its port itself"),
            ("", "never sleeps on its own"),
        ] {
            let said = of(word, true).unwrap();
            assert!(said.starts_with(RUNS_ON) && said.contains(says), "{said}");
            assert_eq!(said.contains("no port"), word == "no_port", "{said}");
        }
        assert_eq!(of("told", false), None);
    }
}
