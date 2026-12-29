//! The turns, on a clock and with stacks that are not real.

#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::time::Duration;

use super::{LIMIT, LOOK_EVERY, Machine, Notice, Now, Part, Patient, Stack, Turns};
use crate::StackKey;

/// Each part by its name, with how long it takes to end once asked (`None`: for ever).
struct Fake {
    now: RefCell<Duration>,
    takes: Vec<(&'static str, Option<Duration>)>,
    asked: RefCell<Vec<(&'static str, Duration)>>,
}

fn stack(name: &str) -> Part {
    Part::Stack(Stack {
        key: StackKey::new(format!("/home/projects/{name}")),
        name: name.to_owned(),
        folder: None,
    })
}

fn name(part: &Part) -> &str {
    match part {
        Part::Stack(s) => &s.name,
        Part::Shared => "shared",
        Part::Engine => "engine",
    }
}

const fn s(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

impl Fake {
    fn of(takes: &[(&'static str, Option<Duration>)]) -> Fake {
        Fake {
            now: RefCell::default(),
            takes: takes.to_vec(),
            asked: RefCell::default(),
        }
    }

    /// When each was asked, in seconds.
    fn asked_at(&self) -> Vec<(&'static str, u64)> {
        let asked = self.asked.borrow();
        asked.iter().map(|(n, at)| (*n, at.as_secs())).collect()
    }

    /// Looks as the app does, until it is over: when that is, and what is left.
    fn run(&self) -> (Duration, Vec<String>) {
        let mut turns = Turns::of(self);
        loop {
            let now = *self.now.borrow();
            if let Now::Over(left) = turns.look(now, self) {
                return (now, left.iter().map(|p| name(p).to_owned()).collect());
            }
            assert!(now <= LIMIT, "it never ends");
            *self.now.borrow_mut() += LOOK_EVERY;
        }
    }
}

impl Machine for Fake {
    fn stacks(&self) -> Option<Vec<Stack>> {
        let parts = self.takes.iter().map(|(n, _)| stack(n));
        let late = *self.now.borrow() < s(2);
        let stacks = parts.filter_map(|p| match p {
            Part::Stack(s) if s.name == "late" && late => None,
            Part::Stack(s) if s.name != "shared" && s.name != "engine" => Some(s),
            _ => None,
        });
        Some(stacks.collect())
    }

    fn ask(&self, part: &Part) {
        let known = self.takes.iter().find(|(n, _)| *n == name(part)).unwrap();
        self.asked.borrow_mut().push((known.0, *self.now.borrow()));
    }

    fn ended(&self, part: &Part) -> bool {
        let Some((_, takes)) = self.takes.iter().find(|(n, _)| *n == name(part)) else {
            return true;
        };
        let asked = self.asked.borrow();
        let at = asked.iter().find(|(n, _)| *n == name(part));
        at.zip(*takes)
            .is_some_and(|((_, at), takes)| *self.now.borrow() >= *at + takes)
    }

    fn waits_for(&self, part: &Part) -> Vec<String> {
        match name(part) {
            "shop" => vec!["db".into(), "worker".into()],
            _ => Vec::new(),
        }
    }
}

#[test]
fn with_nothing_running_the_system_does_not_wait_at_all() {
    let m = Fake::of(&[]);
    assert_eq!(m.run(), (Duration::ZERO, vec![]));
    assert_eq!(m.asked_at(), []);
}

#[test]
fn stacks_stop_together_then_what_they_share_then_the_engine() {
    let m = Fake::of(&[
        ("shop", Some(s(3))),
        ("market", Some(s(5))),
        ("shared", Some(s(2))),
        ("engine", Some(s(1))),
    ]);
    assert_eq!(m.run(), (s(8), vec![]));
    let want = [("shop", 0), ("market", 0), ("shared", 5), ("engine", 7)];
    assert_eq!(m.asked_at(), want);
}

/// One that hangs costs the databases of the others nothing, and the shutdown no more than its limit; it has all of that.
#[test]
fn one_that_hangs_leaves_the_others_their_time() {
    let m = Fake::of(&[
        ("shop", None),
        ("market", Some(s(5))),
        ("shared", Some(s(2))),
        ("engine", Some(s(3))),
    ]);
    assert_eq!(m.run(), (LIMIT, vec!["shop".to_owned()]));
    let want = [("shop", 0), ("market", 0), ("shared", 28), ("engine", 30)];
    assert_eq!(m.asked_at(), want);
    // One that is only slow is not cut off for the sake of a turn that has nothing to do.
    let m = Fake::of(&[("shop", Some(s(37)))]);
    assert_eq!(m.run(), (s(37), vec![]));
}

#[test]
fn it_is_over_in_time_when_nothing_ends_and_nobody_is_asked_twice() {
    let m = Fake::of(&[("shop", None), ("shared", None), ("engine", None)]);
    let left = ["shop", "shared", "engine"].map(str::to_owned).to_vec();
    assert_eq!(m.run(), (LIMIT, left));
    let want = [("shop", 0), ("shared", 28), ("engine", 34)];
    assert_eq!(m.asked_at(), want);
    assert!(LIMIT < s(45), "macOS stops the logout by then");
}

/// A `doze up` was on its way when the first look was taken.
#[test]
fn a_stack_that_starts_meanwhile_is_stopped_too() {
    let m = Fake::of(&[
        ("shop", Some(s(5))),
        ("late", Some(s(4))),
        ("shared", Some(s(1))),
    ]);
    assert_eq!(m.run(), (s(7), vec![]));
    assert_eq!(m.asked_at(), [("shop", 0), ("late", 2), ("shared", 6)]);
}

/// The app did not run for a while (a Mac under load): all are asked, and it is over at once.
#[test]
fn a_first_look_that_comes_too_late_asks_all_and_does_not_wait() {
    let m = Fake::of(&[("shop", None), ("shared", None), ("engine", None)]);
    *m.now.borrow_mut() = s(60);
    assert_eq!(m.run().0, s(60));
    assert_eq!(m.asked_at().len(), 3);
}

#[test]
fn the_notice_names_what_it_waits_for_and_when_it_ends() {
    let m = Fake::of(&[]);
    let n = Notice::of(
        &[stack("shop"), Part::Shared],
        Duration::from_millis(6500),
        &m,
    );
    assert_eq!(
        n.lines,
        ["shop: db, worker", "containers that projects share"]
    );
    assert_eq!(n.foot, "Your Mac goes on by itself, in 34 s at the latest.");
    let six: Vec<Part> = ["a", "b", "c", "d", "e", "f"].map(stack).to_vec();
    let lines = Notice::of(&six, s(50), &m).lines;
    assert_eq!(lines, ["a", "b", "c", "and 3 more"]);
}

/// Every question about the stack `dead` hangs for good, and so does what `lists` says; the others end when asked.
struct Hangs {
    lists: bool,
    asked: std::sync::Mutex<Vec<String>>,
}

impl Hangs {
    fn at(&self, part: &Part) {
        if name(part) == "dead" {
            hang();
        }
    }
}

fn hang() {
    loop {
        std::thread::park();
    }
}

impl Machine for Hangs {
    fn stacks(&self) -> Option<Vec<Stack>> {
        if !self.lists {
            hang();
        }
        let of = |p| match p {
            Part::Stack(s) => s,
            _ => unreachable!(),
        };
        Some(vec![of(stack("dead")), of(stack("shop"))])
    }

    fn ask(&self, part: &Part) {
        self.at(part);
        self.asked.lock().unwrap().push(name(part).to_owned());
    }

    fn ended(&self, part: &Part) -> bool {
        self.at(part);
        self.asked.lock().unwrap().iter().any(|n| n == name(part))
    }

    fn waits_for(&self, part: &Part) -> Vec<String> {
        self.at(part);
        Vec::new()
    }
}

/// Whatever hangs, a look answers at once, the others are asked and seen to end, and it is over at its limit.
#[test]
fn a_machine_that_hangs_holds_up_neither_the_others_nor_the_end() {
    let m = Patient::new(Hangs {
        lists: true,
        asked: std::sync::Mutex::default(),
    });
    let mut turns = Turns::of(&m);
    let mut names = Vec::new();
    // The clock is the test's own: each look is at a time of the forty seconds.
    for at in [0, 1, 27, 28, 29, 34, 35] {
        let began = std::time::Instant::now();
        let Now::Waits(parts) = turns.look(s(at), &m) else {
            unreachable!("over at {at}")
        };
        let said = Notice::of(&parts, s(at), &m);
        assert!(began.elapsed() < s(5), "a look took {:?}", began.elapsed());
        names = parts.iter().map(|p| name(p).to_owned()).collect();
        assert!(!said.lines.is_empty());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(names, ["dead"], "the others ended");
    let mut asked = m.machine().asked.lock().unwrap().clone();
    asked.sort();
    assert_eq!(asked, ["engine", "shared", "shop"]);
    assert_eq!(turns.look(LIMIT, &m), Now::Over(vec![stack("dead")]));
}

/// Not even the list of stacks comes: the rest is asked all the same, and the system goes on in time.
#[test]
fn a_list_that_never_comes_is_not_taken_for_nothing_running() {
    let m = Patient::new(Hangs {
        lists: false,
        asked: std::sync::Mutex::default(),
    });
    let mut turns = Turns::of(&m);
    assert_eq!(turns.look(s(0), &m), Now::Waits(vec![]));
    assert_eq!(Notice::of(&[], s(0), &m).lines, ["looking at what runs"]);
    assert!(m.machine().asked.lock().unwrap().is_empty());
    turns.look(s(28), &m);
    std::thread::sleep(Duration::from_millis(200));
    turns.look(s(34), &m);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(m.machine().asked.lock().unwrap().len(), 2);
    assert_eq!(turns.look(LIMIT, &m), Now::Over(vec![]));
}

/// With no thread to be had a question is not under way: the list of stacks stayed unknown for good, and none was asked to
/// stop.
#[test]
fn a_question_that_found_no_thread_is_asked_at_the_next_look() {
    let machine = Patient::new(Hangs {
        lists: true,
        asked: std::sync::Mutex::default(),
    });
    crate::apart::tests::NONE.set(true);
    let none = machine.stacks();
    machine.ask(&stack("shop"));
    crate::apart::tests::NONE.set(false);
    assert!(none.is_none());
    let asked = machine.machine().asked.lock().unwrap().clone();
    assert_eq!(asked, ["shop"], "asked all the same");
    let began = std::time::Instant::now();
    while machine.stacks().is_none() {
        assert!(began.elapsed() < Duration::from_secs(5), "never known");
    }
}
