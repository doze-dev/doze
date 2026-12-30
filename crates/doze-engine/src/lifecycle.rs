//! The lifecycle of every instance of a stack, with no I/O: `reaped → booting → active ⇄ idle → reaped`, `crashing`,
//! `failed`, `done` (Go's `registry`, plus the exit decision that sat in `runtime.watch`). Time is passed in, so tests
//! drive it with synthetic clocks and arbitrary event sequences (`tests/lifecycle_props.rs`).
//!
//! The async shell ([`crate::Engine`]) holds a [`Table`] under a short lock, never across an await, and does what the
//! table decides.

use crate::error::Error;
use crate::restart::Restart;
use crate::state::{Instance, State};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant, SystemTime};

/// A moment, as both clocks see it: monotonic for every comparison, wall for what is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    pub mono: Instant,
    pub wall: SystemTime,
}

impl Now {
    /// This moment.
    pub fn current() -> Now {
        Now {
            mono: Instant::now(),
            wall: SystemTime::now(),
        }
    }

    /// `self` moved forward by `d` (for tests and deadlines).
    pub fn after(self, d: Duration) -> Now {
        Now {
            mono: self.mono + d,
            wall: self.wall + d,
        }
    }

    fn wall_of(self, t: Instant) -> SystemTime {
        self.wall
            .checked_sub(self.mono.saturating_duration_since(t))
            .unwrap_or(self.wall)
    }
}

/// How an exit by itself ended up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterExit {
    /// Start it again after `delay`; this is attempt `attempt` of `max`.
    Restart {
        delay: Duration,
        attempt: u32,
        max: u32,
    },
    /// The budget is spent: failed.
    GaveUp { max: u32 },
    /// Not restarted: failed, or (a supervised process that exited 0 under `on_failure`) reaped with a note.
    Stays,
}

/// How an instance stopped, for [`Table::exited`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exit<'a> {
    /// Exited 0.
    pub success: bool,
    /// Go's words for it: "exited with status 1".
    pub text: &'a str,
    /// Its restart policy, if it has one.
    pub restart: Option<Restart>,
    /// A long-lived process the engine watches (an app), not a backend that wakes on a connection.
    pub supervised: bool,
    /// The stack is shutting down: nothing restarts.
    pub shutting_down: bool,
}

#[derive(Debug, Clone, Default)]
struct Slot {
    view: Instance,
    started: Option<Instant>,
    /// How many times it was ready after a start.
    ready: u64,
    idle_since: Option<Instant>,
    next_restart: Option<Instant>,
    /// Why it cannot be reached at all (a listener of its that could not be opened): it shows failed with this, and
    /// every start is refused with it, for as long as the stack runs.
    unreachable: Option<String>,
    /// When the failure streak's last failure was (a crash, a start that failed): `restart_count` counts them.
    last_fail: Option<Instant>,
    /// After a failed start, an automatic wake (a connection, a dependant) before this is refused, not started.
    retry_after: Option<Instant>,
    /// Too many failures in a row: it stays failed, and only a person (a command, a file it watches changing, a stop)
    /// lets it start again.
    braked: bool,
    /// Why its last start was blocked (something outside doze it needs is missing), until it runs or fails otherwise:
    /// the journal says it once, and who is refused meanwhile is refused for that.
    blocked: Option<Error>,
    /// It runs, but was not ready in its time ([`Table::mark_late`]): what was missing, and whether it may sleep.
    late: Option<crate::ready::Late>,
    /// What uses it that this engine does not see ([`Table::mark_used`]).
    used: Option<String>,
    /// What it goes on doing with nobody connected ([`Table::mark_working`]).
    work: Option<work::Work>,
    /// What each of its running processes with a health channel last reported, by process name (`health`).
    reports: BTreeMap<String, Vec<doze_module_proto::msg::health::Condition>>,
}

/// What a subscriber of transitions compares (Go's `instSig`): connection churn alone is not a transition.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sig {
    state: State,
    healthy: Option<bool>,
    conditions: Vec<doze_module_proto::msg::health::Condition>,
    last_error: String,
    tainted: bool,
    restarts: u32,
    keep_awake: bool,
    off: bool,
}

/// Every instance's lifecycle. See the module docs.
#[derive(Debug, Default)]
pub struct Table {
    slots: BTreeMap<String, Slot>,
    version: u64,
    touched: BTreeSet<String>,
    last_sig: BTreeMap<String, Sig>,
}

impl Table {
    /// An empty table.
    pub fn new() -> Table {
        Table::default()
    }

    /// Bumped by every change, connection churn included (what a "something changed" watcher waits on).
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The state of `name`, if it is known.
    pub fn state(&self, name: &str) -> Option<State> {
        self.slots.get(name).map(|s| s.view.state)
    }

    /// A copy of `name` as of `now`.
    pub fn get(&self, name: &str, now: Now) -> Option<Instance> {
        self.slots.get(name).map(|s| view_of(s, now))
    }

    /// How many times it was ready after a start.
    pub fn times_ready(&self, name: &str) -> u64 {
        self.slots.get(name).map_or(0, |s| s.ready)
    }

    /// It is, once more.
    pub fn is_ready(&mut self, name: &str) {
        self.slot(name).ready += 1;
    }

    /// Copies of every instance, sorted by name.
    pub fn snapshot(&self, now: Now) -> Vec<Instance> {
        self.slots.values().map(|s| view_of(s, now)).collect()
    }

    /// Instances whose observable state changed since the last call (lossy feed; Go's `emit` signature check).
    pub fn take_transitions(&mut self, now: Now) -> Vec<Instance> {
        let mut out = Vec::new();
        for name in std::mem::take(&mut self.touched) {
            let Some(slot) = self.slots.get(&name) else {
                continue;
            };
            let sig = sig_of(&slot.view);
            if self.last_sig.get(&name) != Some(&sig) {
                self.last_sig.insert(name, sig);
                out.push(view_of(slot, now));
            }
        }
        out
    }

    fn slot(&mut self, name: &str) -> &mut Slot {
        self.version = self.version.wrapping_add(1);
        self.touched.insert(name.to_string());
        self.slots.entry(name.to_string()).or_insert_with(|| Slot {
            view: Instance {
                name: name.to_string(),
                ..Instance::default()
            },
            ..Slot::default()
        })
    }

    /// Makes `name` known (reaped) without changing anything else.
    pub fn declare(&mut self, name: &str) {
        self.slot(name);
    }

    /// Forgets `name` (removed from the stack at run time); watchers see the version move.
    pub fn forget(&mut self, name: &str) {
        self.version = self.version.wrapping_add(1);
        self.slots.remove(name);
        self.touched.remove(name);
        self.last_sig.remove(name);
    }

    /// A start began; it clears the previous failure and what described an earlier process. Holds and the restart
    /// budget stay (Go: a restart that is booting still shows "try n of m").
    pub fn mark_booting(&mut self, name: &str) {
        let s = self.slot(name);
        s.view.backend.clear();
        s.view.pid = 0;
        s.view.healthy = None;
        health::clear(s);
        s.started = None;
        s.idle_since = None;
        s.late = None;
        work::over(s);
        // Of its own restart the reason of the crash stays, until it runs: it may be all there is to see for a while.
        if s.view.state != State::Crashing {
            s.view.last_error.clear();
        }
        s.view.state = State::Booting;
    }

    /// Records the latest failure without changing the state.
    pub fn set_error(&mut self, name: &str, msg: &str) {
        self.slot(name).view.last_error = msg.to_string();
    }

    /// Marks its declared structure known-incomplete (a convergence or setup failed), or clears that (only a
    /// successful convergence does).
    pub fn set_tainted(&mut self, name: &str, tainted: bool) {
        self.slot(name).view.tainted = tainted;
    }

    /// Records the last health probe; the same answer again moves no version (a watcher is not woken by each probe).
    pub fn set_healthy(&mut self, name: &str, healthy: bool) {
        if self
            .slots
            .get(name)
            .is_some_and(|s| s.view.healthy == Some(healthy))
        {
            return;
        }
        self.slot(name).view.healthy = Some(healthy);
    }

    /// How the reaper treats it: never, or after its own time (`None`: the stack's).
    pub fn set_idle_policy(&mut self, name: &str, always_on: bool, idle_after: Option<Duration>) {
        let s = self.slot(name);
        s.view.always_on = always_on;
        s.view.idle_after = idle_after;
    }

    /// Takes it out of this run (`off`) or puts it back.
    pub fn set_off(&mut self, name: &str, off: bool) {
        self.slot(name).view.off = off;
    }

    /// It cannot be reached at all, for `why` (its address is taken): failed with that, until [`Table::set_reachable`].
    pub fn set_unreachable(&mut self, name: &str, why: &str) {
        self.mark_failed(name, why);
        self.slot(name).unreachable = Some(why.to_string());
    }

    /// Its address could be had after all: asleep, and it starts as any other.
    pub fn set_reachable(&mut self, name: &str) {
        if self.slot(name).unreachable.take().is_some() {
            self.mark_reaped(name);
        }
    }

    /// Why it cannot be reached, if it cannot ([`Table::set_unreachable`]).
    pub fn unreachable(&self, name: &str) -> Option<&str> {
        self.slots.get(name).and_then(|s| s.unreachable.as_deref())
    }

    /// Whether it was taken out of this run.
    pub fn is_off(&self, name: &str) -> bool {
        self.slots.get(name).is_some_and(|s| s.view.off)
    }

    /// Flips the pin and returns the new value.
    pub fn toggle_pin(&mut self, name: &str) -> bool {
        let s = self.slot(name);
        s.view.keep_awake = !s.view.keep_awake;
        s.view.keep_awake
    }

    /// A start finished: running at `backend` as `pid`.
    pub fn mark_running(&mut self, name: &str, backend: &str, pid: u32, now: Now) {
        let s = self.slot(name);
        s.view.backend = backend.to_string();
        s.view.pid = pid;
        s.started = Some(now.mono);
        s.late = None;
        s.view.last_error.clear();
        s.view.restart_max = 0;
        s.next_restart = None;
        s.retry_after = None;
        s.blocked = None;
        if s.view.conns > 0 || s.view.always_on {
            s.view.state = State::Active;
            s.idle_since = None;
        } else {
            s.view.state = State::Idle;
            s.idle_since = Some(now.mono);
        }
    }

    /// Nothing runs any more (stopped on purpose, or exited).
    pub fn mark_reaped(&mut self, name: &str) {
        let s = self.slot(name);
        clear_runtime(s);
        s.view.state = State::Reaped;
    }

    /// Nothing runs, and `msg` says what went wrong.
    pub fn mark_failed(&mut self, name: &str, msg: &str) {
        let s = self.slot(name);
        clear_runtime(s);
        s.view.state = State::Failed;
        s.view.last_error = msg.to_string();
    }

    /// A command that runs to completion exited 0.
    pub fn mark_done(&mut self, name: &str) {
        let s = self.slot(name);
        clear_runtime(s);
        s.view.state = State::Done;
        s.view.last_error.clear();
    }

    /// An intentional stop: the restart budget starts over, and the brake is let go.
    pub fn reset_restart(&mut self, name: &str) {
        let s = self.slot(name);
        s.view.restart_count = 0;
        s.last_fail = None;
        s.retry_after = None;
        s.braked = false;
    }

    /// One more hold (a client connection, or a running dependant). An idle instance becomes active.
    pub fn acquire(&mut self, name: &str) -> u32 {
        let s = self.slot(name);
        s.view.conns = s.view.conns.saturating_add(1);
        s.idle_since = None;
        work::over(s);
        if s.view.state == State::Idle {
            s.view.state = State::Active;
        }
        s.view.conns
    }

    /// One hold fewer. At zero the idle time starts, and an active instance that may sleep becomes idle.
    pub fn release(&mut self, name: &str, now: Now) -> u32 {
        let s = self.slot(name);
        s.view.conns = s.view.conns.saturating_sub(1);
        if s.view.conns == 0 {
            s.idle_since = Some(now.mono);
            if s.view.state == State::Active && !s.view.always_on {
                s.view.state = State::Idle;
            }
        }
        s.view.conns
    }

    /// The instances the reaper stops now: idle, held by nothing, not pinned, for at least their own idle time or
    /// else `default` (none: never). Sorted.
    pub fn reapable(&self, default: Option<Duration>, now: Now) -> Vec<String> {
        self.sleep_times(default)
            .filter(|(_, at)| now.mono >= *at)
            .map(|(name, _)| name.to_owned())
            .collect()
    }

    /// Each instance that will sleep if nothing changes, and when: idle, unheld, unpinned, its own idle time (else
    /// `default`) after it went idle. By name order.
    pub fn sleep_times(&self, default: Option<Duration>) -> impl Iterator<Item = (&str, Instant)> {
        self.slots
            .iter()
            .filter_map(move |(name, s)| Some((name.as_str(), sleeps_at(s, default)?)))
    }

    /// The idle time of `name` starts over at `now`, if it is running one. A start that has just finished calls
    /// this: the time its `on_ready` steps took is not time it sat unused.
    pub fn idle_from(&mut self, name: &str, now: Now) {
        let s = self.slot(name);
        if s.idle_since.is_some() {
            s.idle_since = Some(now.mono);
        }
    }

    /// When the first instance becomes [`Table::reapable`], if any will without something else changing first. The
    /// reaper sleeps until then instead of looking every second: nothing that could sleep, no wakeup.
    pub fn next_reap(&self, default: Option<Duration>) -> Option<Instant> {
        self.sleep_times(default).map(|(_, at)| at).min()
    }
}

/// When `s` sleeps if nothing changes: idle, unheld, unpinned, its own idle time (else `default`) after it went idle;
/// one that is late not while it may be setting itself up ([`crate::ready::Late::setting_up`]), and none while it is in
/// use in a way this engine was told of ([`Table::mark_used`]).
fn sleeps_at(s: &Slot, default: Option<Duration>) -> Option<Instant> {
    let own = s.view.idle_after.filter(|d| !d.is_zero());
    let limit = own.or(default).filter(|d| !d.is_zero())?;
    let held = s.view.keep_awake || s.view.conns != 0 || late::held(s) || used::held(s);
    if held || s.view.state != State::Idle {
        return None;
    }
    s.idle_since?.checked_add(limit)
}

/// What describes a running process goes. Holds stay: whoever holds it (a running dependant, an open client) still
/// does, and releases it later; Go zeroed them here, so those releases under-counted the next start.
fn clear_runtime(s: &mut Slot) {
    s.view.backend.clear();
    s.view.pid = 0;
    s.started = None;
    s.idle_since = None;
    // What a late one was waiting for is no news of one that does not run.
    if s.late.take().is_some_and(|l| l.why == s.view.last_error) {
        s.view.last_error.clear();
    }
    s.used = None;
    work::over(s);
    s.view.healthy = None;
    health::clear(s);
    s.view.restart_max = 0;
    s.next_restart = None;
}

fn view_of(s: &Slot, now: Now) -> Instance {
    let mut v = s.view.clone();
    v.started_at = s.started.map(|t| now.wall_of(t));
    // One that is not to sleep has no idle time to count down.
    let idle = s.idle_since.filter(|_| !late::held(s) && !used::held(s));
    v.idle_since = idle.map(|t| now.wall_of(t));
    v.next_restart = s.next_restart.map(|t| now.wall_of(t));
    // Whatever else moved it (a stop says reaped), an instance nothing can reach is failed, and says why.
    if let Some(why) = &s.unreachable {
        v.state = State::Failed;
        v.last_error.clone_from(why);
    }
    v
}

fn sig_of(v: &Instance) -> Sig {
    Sig {
        state: v.state,
        healthy: v.healthy,
        conditions: v.conditions.clone(),
        last_error: v.last_error.clone(),
        tainted: v.tainted,
        restarts: v.restart_count,
        keep_awake: v.keep_awake,
        off: v.off,
    }
}

#[path = "lifecycle_health.rs"]
mod health;
pub use health::Change;

#[path = "lifecycle_late.rs"]
mod late;

#[path = "lifecycle_used.rs"]
mod used;
#[path = "lifecycle_work.rs"]
mod work;

#[path = "lifecycle_fail.rs"]
mod fail;
pub use fail::{AfterFail, BLOCKED_RECHECK, BRAKED};

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
