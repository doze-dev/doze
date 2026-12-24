//! What Home says of the containers several stacks share: counted once, in no stack's figures. They are read from
//! doze's own daemon for them (`crate::Hub::sharing`), whose journal has their wakes, sleeps and the parts it made;
//! Home never names that daemon, only its containers.

use std::collections::HashMap;
use std::time::SystemTime;

use doze_containers_view::format::bytes;
use doze_display::{self as words, Cause, EventKind, Look, SHARED_MARK, Tone, first_line};

use super::tiles::{Asleep, Containers, Holder, Part, Running};
use super::wakes::{Recent, Wake, took};
use super::{kept, name_of};
use crate::overview::and_list;
use crate::page::time::Zone;
use crate::shared::{Seen, Shared, all, called, on_disk};
use crate::view::StackView;

/// The shared containers and the daemon that runs them, as Home reads them.
#[derive(Debug, Default)]
pub struct Once<'a> {
    owner: Option<&'a StackView>,
    list: Vec<Shared>,
}

impl<'a> Once<'a> {
    /// From doze's own daemon, the stacks, and the disk.
    #[must_use]
    pub fn new(owner: Option<&'a StackView>, stacks: &'a [StackView]) -> Once<'a> {
        Once::of(Seen {
            owner,
            stacks,
            folder: &on_disk,
        })
    }

    pub(super) fn of(seen: Seen<'a>) -> Once<'a> {
        Once {
            owner: seen.owner,
            list: all(seen),
        }
    }

    /// How many are awake, of how many: each counts once however many stacks use it.
    #[must_use]
    pub fn awake(&self) -> (usize, usize) {
        // A stopped stack's containers that nobody runs are not up: only those doze runs now are services here.
        let up = self.list.iter().filter(|s| !s.block.is_empty());
        up.fold((0, 0), |(awake, all), s| {
            (awake + usize::from(words::awake_now(&s.words())), all + 1)
        })
    }

    fn asleep(&self) -> Vec<&Shared> {
        self.list
            .iter()
            .filter(|s| words::look(&s.words()) == Look::Asleep)
            .collect()
    }

    /// What a sentence calls the container of `block`: `postgres`, or `postgres:18` beside another version of it.
    fn said(&self, block: &str) -> String {
        let Some(s) = self.list.iter().find(|s| s.block == block) else {
            return block.to_owned();
        };
        let name = called(&s.image);
        let versions = self.list.iter().filter(|o| called(&o.image) == name);
        if versions.count() > 1 {
            s.name.clone()
        } else {
            name.to_owned()
        }
    }

    /// Their memory in "Running now", once. The engine's share holds a container's memory already; without that share
    /// it is one of its own.
    pub(super) fn count_running(&self, out: &mut Running) {
        if self.list.is_empty() {
            return;
        }
        "shared containers are counted once".clone_into(&mut out.note);
        let ram: u64 = self
            .list
            .iter()
            .filter(|s| words::awake_now(&s.words()))
            .map(|s| u64::try_from(s.view.ram).unwrap_or(0))
            .sum();
        if ram == 0 || out.parts.iter().any(|p| p.holder == Holder::Engine) {
            return;
        }
        out.parts.push(Part {
            holder: Holder::Engine,
            bytes: ram,
            said: format!("{SHARED_MARK} {}", bytes(ram)),
        });
        if !out.total.is_empty() {
            out.total = bytes(out.parts.iter().map(|p| p.bytes).sum());
        }
    }

    /// The asleep ones among all that sleep, and where each sleeps: `5 in shop · shared valkey`.
    pub(super) fn count_asleep(&self, out: &mut Asleep, stacks: &[StackView]) {
        let ours = self.asleep();
        if ours.is_empty() {
            return;
        }
        let theirs: Vec<(String, usize)> = stacks
            .iter()
            .map(|st| (name_of(st), kept::asleep(st).len()))
            .filter(|(_, n)| *n > 0)
            .collect();
        let named: Vec<String> = ours.iter().map(|s| self.said(&s.block)).collect();
        let mut at: Vec<String> = match theirs.as_slice() {
            few @ ([] | [_] | [_, _]) => few
                .iter()
                .map(|(name, n)| format!("{n} in {name}"))
                .collect(),
            many => {
                let n: usize = many.iter().map(|(_, n)| n).sum();
                vec![format!("{n} in {} stacks", many.len())]
            }
        };
        at.push(format!("{SHARED_MARK} {}", and_list(&named)));
        let before: usize = out.count.parse().unwrap_or(0);
        let n = before + ours.len();
        out.count = n.to_string();
        out.sub = if n == 1 { "service" } else { "services" }.to_owned();
        out.at = at.join(" · ");
        out.line.clone_from(&out.at);
        // What is kept free is said only when it is known of every one: a shared one's last run is its own daemon's.
        out.free = None;
    }

    /// `1 shared by market and shop`, `2 shared by 3 stacks`.
    pub(super) fn say_containers(&self, out: &mut Containers) {
        if self.list.is_empty() {
            return;
        }
        let mut by: Vec<String> = Vec::new();
        for u in self.list.iter().flat_map(Shared::using) {
            if !by.contains(&u.stack) {
                by.push(u.stack.clone());
            }
        }
        let who = match by.len() {
            0 => String::new(),
            1 | 2 => format!(" by {}", and_list(&by)),
            n => format!(" by {n} stacks"),
        };
        out.shared = format!("{} {SHARED_MARK}{who}", self.list.len());
    }

    /// Their wakes, one for all the stacks: `postgres`, in no stack.
    pub(super) fn wakes(&self) -> Vec<Wake> {
        let mut out: Vec<Wake> = self.owner.map(super::wakes::of_stack).unwrap_or_default();
        for w in &mut out {
            w.instance = self.said(&w.instance);
            SHARED_MARK.clone_into(&mut w.stack);
        }
        out
    }

    /// What happened to the container of `block`, newest first: its page's Activity, in Recent's own lines.
    #[must_use]
    pub fn activity(&self, block: &str, now: SystemTime, zone: Zone) -> Vec<Recent> {
        let mut all = self.recent(now, zone);
        all.retain(|(_, r)| r.instance == block);
        all.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
        all.into_iter().map(|(_, r)| r).collect()
    }

    /// Their lines of Recent, each with when it was.
    pub(super) fn recent(&self, now: SystemTime, zone: Zone) -> Vec<(SystemTime, Recent)> {
        let Some(o) = self.owner else {
            return Vec::new();
        };
        let today = zone.midnight(now);
        let mut asked: HashMap<String, Cause> = HashMap::new();
        let mut out = Vec::new();
        for e in o.events.said() {
            if e.kind == EventKind::Wake {
                asked.insert(e.instance.clone(), e.cause.clone());
                continue;
            }
            let cause = asked.remove(&e.instance).unwrap_or_default();
            let Some((what, why, tone)) = self.line(e, &cause) else {
                continue;
            };
            let row = Recent {
                at: super::wakes::stamp(e.time, today, zone),
                what,
                why,
                tone,
                key: String::new(),
                instance: e.instance.clone(),
            };
            out.push((e.time, row));
        }
        out
    }

    /// What a stack has of its own in the container of `block`: a `database` where it signs in, else its `part`.
    fn kept_in(&self, block: &str) -> &'static str {
        match self.list.iter().find(|s| s.block == block) {
            Some(s) if s.signs_in() => "database",
            _ => "part",
        }
    }

    /// One line: what happened and why. A container is named as people say it, and said to be shared.
    fn line(&self, e: &words::Event, woke: &Cause) -> Option<(String, String, Tone)> {
        let name = self.said(&e.instance);
        let its = |what: &str, why: Option<String>, tone: Tone| {
            let why: Vec<String> = std::iter::once(SHARED_MARK.to_owned())
                .chain(why.filter(|w| !w.is_empty()))
                .collect();
            Some((format!("{name} {what}"), why.join(" · "), tone))
        };
        let part = |what: &str, tone: Tone| {
            let (stack, why) = e.detail.split_once(": ").unwrap_or((&e.detail, ""));
            let mut at = format!("in the {SHARED_MARK} {name}");
            if !why.is_empty() {
                at.push_str(" · ");
                at.push_str(first_line(why));
            }
            Some((format!("{stack}’s {what}"), at, tone))
        };
        match &e.kind {
            EventKind::Ready => {
                let mut why = format!("in {}", took(e.took));
                if let Some(b) = super::wakes::because(woke) {
                    why = format!("{why} · {b}");
                }
                its("woke", Some(why), Tone::Bright)
            }
            EventKind::Sleep => {
                let why = match e.cause {
                    Cause::Idle => Some("nobody was connected".to_owned()),
                    Cause::Command => Some("you asked".to_owned()),
                    _ => None,
                };
                its("slept", why, Tone::Text)
            }
            EventKind::Crash => its(
                "crashed",
                Some(first_line(&e.detail).to_owned()),
                Tone::Warn,
            ),
            EventKind::Restart => its("restarted", None, Tone::Text),
            EventKind::GiveUp => its(
                "gave up restarting",
                Some(first_line(&e.detail).to_owned()),
                Tone::Bad,
            ),
            EventKind::Failed => its(
                "failed to start",
                Some(first_line(&e.detail).to_owned()),
                Tone::Bad,
            ),
            EventKind::Other(k) => match k.as_str() {
                "share.made" => part(&format!("{} made", self.kept_in(&e.instance)), Tone::Text),
                "share.failed" => part("setup failed", Tone::Bad),
                "share.removed" => part("data deleted", Tone::Text),
                _ => None,
            },
            _ => None,
        }
    }
}
