//! The Mac powers off, restarts or logs out, and waits for the app: what is stopped, in what order, and for how long.
//!
//! macOS gives a program without a window about 3 s: SIGTERM, then SIGKILL. A database that needs longer is cut off. An
//! app may answer its quit later, up to 45 s, so the app stops what doze runs meanwhile, in turns:
//!
//! | turn | what | how | the next turn begins, at the latest |
//! |---|---|---|---|
//! | 1 | every stack that runs or starts, all at once, and one that starts meanwhile | `doze down`: what was awake is written down first, then dependants before what they need, each with the time it declares. A `doze up` that boots the stack has it wait: a daemon that was not asked within 3 s is asked directly | 28 s |
//! | 2 | doze's daemon for the containers that projects share | asked to stop, which does the same | 34 s |
//! | 3 | the containers engine | its other containers sleep, then its virtual machine powers off, which puts on the disk what containers wrote | (over at 40 s) |
//!
//! A turn begins once the one before is over, or at its time; what is late then is waited for all the same, to the end.
//! Nothing is killed here: what has not ended after [`LIMIT`] was
//! asked to, and the system's own signals end it.
//!
//! [`Turns`] decides and knows neither a clock nor a process; [`Real`] is the machine, asked through [`Patient`], so that
//! one part that hangs keeps no other from its turn; the app draws [`Notice`] and lets
//! the system go on.

mod patient;
mod real;

use std::path::PathBuf;
use std::time::Duration;

pub use patient::Patient;
pub use real::Real;

use crate::StackKey;

/// How long the whole of it may take. macOS stops the logout itself after 45 s, and says that the app did it.
pub const LIMIT: Duration = Duration::from_secs(40);
/// When each turn makes way for the next at the latest, counted from the start. A database stops in much less than the 6 s of
/// the last two; an app that hangs must not take that from it.
const UNTIL: [Duration; 3] = [Duration::from_secs(28), Duration::from_secs(34), LIMIT];
/// How often it is looked at what has ended.
pub const LOOK_EVERY: Duration = Duration::from_millis(200);

/// A running stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stack {
    pub key: StackKey,
    pub name: String,
    /// The folder of its doze.hcl, when its record says one.
    pub folder: Option<PathBuf>,
}

/// One thing that is stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Stack(Stack),
    /// The containers that projects share.
    Shared,
    /// The containers engine.
    Engine,
}

/// What doze runs on this machine.
pub trait Machine {
    /// The project stacks that run or start; `None` while that is not known.
    fn stacks(&self) -> Option<Vec<Stack>>;
    /// Asks `part` to stop, and does not wait for it.
    fn ask(&self, part: &Part);
    /// Whether nothing of `part` runs, or what was asked of it is over.
    fn ended(&self, part: &Part) -> bool;
    /// What `part` still waits for, by name, when it says so.
    fn waits_for(&self, part: &Part) -> Vec<String>;
}

/// How far it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Now {
    /// These have not ended.
    Waits(Vec<Part>),
    /// The system may go on. These have not ended.
    Over(Vec<Part>),
}

/// The turns, from the first to the last.
#[derive(Debug)]
pub struct Turns {
    turns: [Vec<Part>; 3],
    /// The turn it is.
    at: usize,
    /// Whether what is in it was asked.
    asked: bool,
    /// Whether the machine has said which stacks there are.
    known: bool,
}

impl Turns {
    /// Of what runs on `machine` now.
    pub fn of(machine: &dyn Machine) -> Turns {
        let stacks = machine.stacks();
        let known = stacks.is_some();
        let stacks = stacks.into_iter().flatten().map(Part::Stack).collect();
        Turns {
            known,
            turns: [stacks, vec![Part::Shared], vec![Part::Engine]],
            at: 0,
            asked: false,
        }
    }

    /// Takes in the stacks that came since the first look: a `doze up` was on its way.
    fn join(&mut self, machine: &dyn Machine) {
        let Some(first) = self.turns.first_mut() else {
            return;
        };
        let is = |p: &Part, s: &Stack| matches!(p, Part::Stack(o) if o.key == s.key);
        let Some(stacks) = machine.stacks() else {
            return;
        };
        self.known = true;
        for s in stacks {
            if first.iter().any(|p| is(p, &s)) {
                continue;
            }
            let part = Part::Stack(s);
            if self.asked {
                machine.ask(&part);
            }
            first.push(part);
        }
    }

    /// A look, `since` after the start: asks whoever's turn it is.
    pub fn look(&mut self, since: Duration, machine: &dyn Machine) -> Now {
        let open = |parts: &[Part]| -> Vec<Part> {
            let open = parts.iter().filter(|p| !machine.ended(p));
            open.cloned().collect()
        };
        if self.at == 0 {
            self.join(machine);
        }
        while let (Some(parts), Some(until)) = (self.turns.get(self.at), UNTIL.get(self.at)) {
            let left = open(parts);
            if !self.asked {
                left.iter().for_each(|p| machine.ask(p));
                self.asked = true;
            }
            let over = left.is_empty() && self.known;
            if !over && since < *until {
                break;
            }
            self.at += 1;
            self.asked = false;
        }
        // This turn's, and what was late in the turns before.
        let begun = self.turns.iter().take(self.at + 1);
        let left: Vec<Part> = begun.flat_map(|parts| open(parts)).collect();
        if (left.is_empty() && self.known) || since >= LIMIT {
            Now::Over(left)
        } else {
            Now::Waits(left)
        }
    }
}

/// What the app shows meanwhile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    /// What it waits for, a line each.
    pub lines: Vec<String>,
    pub foot: String,
}

/// Most lines of a [`Notice`], the last of which may stand for the rest.
pub const MOST_LINES: usize = 4;

impl Notice {
    /// For what has not ended `since` the start.
    pub fn of(waits: &[Part], since: Duration, machine: &dyn Machine) -> Notice {
        let line = |part: &Part| {
            let what = match part {
                Part::Stack(s) => s.name.clone(),
                Part::Shared => "containers that projects share".to_owned(),
                Part::Engine => "the containers engine".to_owned(),
            };
            match machine.waits_for(part).as_slice() {
                [] => what,
                names => format!("{what}: {}", names.join(", ")),
            }
        };
        let mut lines: Vec<String> = waits.iter().map(line).collect();
        if lines.len() > MOST_LINES {
            let more = lines.len() + 1 - MOST_LINES;
            lines.truncate(MOST_LINES - 1);
            lines.push(format!("and {more} more"));
        }
        if lines.is_empty() {
            lines.push("looking at what runs".to_owned());
        }
        let left = LIMIT.saturating_sub(since).as_secs_f64().ceil();
        Notice {
            title: "Stopping what doze runs, so that it can save its data".to_owned(),
            lines,
            foot: format!("Your Mac goes on by itself, in {left} s at the latest."),
        }
    }
}

#[cfg(test)]
mod tests;
