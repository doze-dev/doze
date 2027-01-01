//! Stopping, the crash watcher and restart timers: the shell side of the machine's stop, exit and restart decisions.
//! A stop runs as its own task, so a caller that gives up waiting (a dropped future, an aborted reaper) never leaves
//! a process running that nothing tracks: the unit stays the machine's (as stopping) until the task reports it gone.

use crate::engine::Engine;
use crate::error::Error;
use crate::events::Cause;
use crate::exec::{Grace, MAX_STOP_GRACE, Why};
use crate::lifecycle::Now;
use crate::state::State;
use crate::steps::{self, Moment, STOP_PATIENCE};
use crate::supervise::{Ended, Handle};
use std::time::Duration;
use tokio::task::JoinHandle;

/// How long the shutdown stops things in order (dependants first, each with its grace), all waves together. Past it,
/// the rest is stopped at once ([`Engine::shutdown_within`]): a stuck stop at the top of a chain must not keep the
/// shutdown, or the databases at the bottom of it, waiting for ever.
pub const SHUTDOWN_LIMIT: Duration = Duration::from_secs(120);
/// The grace of a stop made in a hurry ([`Engine::hurry`]): no stop steps, no patience,
/// and this long after the signal before the kill.
pub const HURRY_GRACE: Duration = Duration::from_secs(2);
/// After the deadline, how long the rest gets: the most one may declare, and room for its `stop` steps.
pub const REST_WAIT: Duration = MAX_STOP_GRACE.saturating_add(Duration::from_secs(20));
/// How long the last kills get to be reaped and said.
const REAP_WAIT: Duration = Duration::from_secs(1);
/// A [`crate::machine::Machine::mark`] past every start.
const ALL: u64 = u64::MAX;

impl Engine {
    /// Stops `name` if it runs, cancels a start in flight and a pending restart, and releases the needs it held once
    /// it is gone. An intentional stop resets the restart budget, so nothing respawns behind it.
    pub async fn stop(&self, name: &str, cause: Cause) -> Result<(), Error> {
        self.ours(name)?;
        let fx = self.update(|c| {
            unwatch(c, name);
            if let (Cause::Command, Some(l)) = (&cause, c.live.get_mut(name)) {
                l.saves.forgive();
            }
            c.m.stop(name, cause)
        })?;
        for w in self.run(fx) {
            let _ = w.await;
        }
        Ok(())
    }

    /// [`Engine::stop`], and waits until nothing of `name` is left: also of what somebody else is stopping already.
    pub async fn stop_whole(&self, name: &str, cause: Cause) -> Result<(), Error> {
        self.stop(name, cause).await?;
        self.ended(name).await;
        Ok(())
    }

    /// Comes back once nothing of `name` is on its way out: a stop that somebody else began is over. It stops nothing.
    pub async fn ended(&self, name: &str) {
        let mut changes = self.changes();
        while self.update(|c| c.m.ending(name)) {
            let tick = Duration::from_millis(100);
            let _ = tokio::time::timeout(tick, changes.changed()).await;
        }
    }

    /// The run of `name` there is now, for [`Engine::stop_run`]; `None` when none runs, or its stop has begun.
    pub fn run_of(&self, name: &str) -> Option<u64> {
        self.update(|c| c.m.unit(name))
    }

    /// [`Engine::stop`] of `run` ([`Engine::run_of`]) and of no later one: what was decided from a look at one run never
    /// stops, or cancels the start of, the next.
    pub async fn stop_run(&self, name: &str, run: u64, cause: Cause) -> Result<(), Error> {
        let fx = self.update(|c| c.m.stop_unit(name, run, cause))?;
        for w in self.run(fx) {
            let _ = w.await;
        }
        Ok(())
    }

    /// Stops everything there is now (cancelling starts and restarts) and waits, within the shutdown limit (120 s), until
    /// it is gone. A connection that comes to an instance on its way out waits, and wakes it again, as after
    /// [`Engine::stop`]: that start is left.
    pub async fn stop_all(&self, cause: Cause) {
        let deadline = tokio::time::Instant::now() + SHUTDOWN_LIMIT;
        let (mark, fx) = self.update(|c| {
            c.live.values_mut().for_each(|l| l.saves.end());
            (c.m.mark(), c.m.stop_all(cause.clone()))
        });
        for w in self.run(fx) {
            let _ = tokio::time::timeout_at(deadline, w).await;
        }
        if !self.wait_quiet(mark, cause, deadline).await {
            tracing::warn!("stopping took longer than {SHUTDOWN_LIMIT:?}; giving up waiting");
        }
    }

    /// Stops for good: no start and no restart from now on (a start in flight is stopped as soon as it registers),
    /// then everything is stopped, dependants first, within the shutdown limit (120 s). One way.
    pub async fn shutdown(&self) {
        self.shutdown_within(SHUTDOWN_LIMIT).await;
    }

    /// [`Engine::shutdown`] with `limit` for the whole ordered part, every wave included. When it runs out, what still waits
    /// for its dependants waits no longer: it is stopped now, all at once. Each has the time it declares all the same, what
    /// is being stopped already the rest of its own: a database at the bottom of a chain must not be killed for an app at
    /// the top. Whatever is there after that is killed, and each kill is said, in the log and the journal, before this
    /// returns ([`REST_WAIT`] and a moment after the deadline at most): nothing is left for the daemon's exit to kill
    /// unsaid or orphan.
    pub async fn shutdown_within(&self, limit: Duration) {
        let deadline = tokio::time::Instant::now() + limit;
        let ordered = async {
            let fx = self.update(|c| c.m.shutdown());
            for w in self.run(fx) {
                let _ = w.await;
            }
            self.wait_quiet(ALL, Cause::Shutdown, deadline).await
        };
        if let Ok(true) = tokio::time::timeout_at(deadline, ordered).await {
            return;
        }
        tracing::warn!(
            "stopping in order took longer than {}s; stopping the rest now, each with its own time",
            limit.as_secs()
        );
        let fx = self.update(|c| c.m.stop_together());
        drop(self.run(fx));
        let until = tokio::time::Instant::now() + REST_WAIT;
        if self.wait_quiet(ALL, Cause::Shutdown, until).await {
            return;
        }
        // Still there: killed now, and given a moment to be reaped, so each kill is said rather than done unsaid by
        // the daemon's exit.
        for h in self.update(|c| c.handles.values().cloned().collect::<Vec<Handle>>()) {
            h.kill(Why::OutOfTime);
        }
        let reaped = tokio::time::Instant::now() + REAP_WAIT;
        if !self.wait_quiet(ALL, Cause::Shutdown, reaped).await {
            tracing::warn!("the shutdown's kills had not all been reaped {REAP_WAIT:?} later");
        }
    }

    /// Told to stop now, by a person who takes the loss: no more waiting for dependants. Whatever is not being stopped yet is stopped
    /// now in a hurry (no stop steps, a 2 s grace), and whatever is still being stopped 2 s from now is killed.
    pub fn hurry(&self) {
        let fx = self.update(|c| c.m.hurry());
        drop(self.run(fx));
        // After the hurry: the stops it just made are on the list too.
        let stopping = self.stopping_handles();
        doze_os::task::spawn(async move {
            tokio::time::sleep(HURRY_GRACE).await;
            for h in &stopping {
                h.kill(Why::ToldNow);
            }
        });
    }

    /// What a stop still has to wait for: every instance that runs, starts, or is on its way out.
    pub fn left(&self) -> Vec<String> {
        self.update(|c| c.m.left())
    }

    /// The handles of the units being stopped.
    fn stopping_handles(&self) -> Vec<Handle> {
        self.update(|c| {
            c.m.stopping_units()
                .iter()
                .filter_map(|g| c.handles.get(g).cloned())
                .collect()
        })
    }

    /// Waits until what had begun by `mark` is gone (true) or `deadline` passes (false), stopping what of it registers
    /// meanwhile.
    async fn wait_quiet(&self, mark: u64, cause: Cause, deadline: tokio::time::Instant) -> bool {
        let mut changes = self.changes();
        loop {
            let fx = self.update(|c| {
                if c.m.quiet_since(mark) {
                    None
                } else {
                    Some(c.m.stop_begun_by(mark, cause.clone()))
                }
            });
            let Some(fx) = fx else { return true };
            for w in self.run(fx) {
                let _ = tokio::time::timeout_at(deadline, w).await;
            }
            let tick = tokio::time::Instant::now() + Duration::from_millis(100);
            if tokio::time::timeout_at(tick.min(deadline), changes.changed())
                .await
                .is_err()
                && tokio::time::Instant::now() >= deadline
            {
                return false;
            }
        }
    }

    /// Stops what a previous daemon of this stack left running (its recorded pids), each asked the way its plan said
    /// and given its grace before any kill, and returns what it stopped. It is for a daemon's start, before anything
    /// can ask this engine for a start: it refuses unless the engine is quiet (nothing starting, running, being
    /// stopped or waiting to restart), since this engine's own processes match their records too. The wait runs on a
    /// blocking thread, with the engine's lock free; what needs another goes before it by `holds` (none:
    /// all at once); `say` is told what is being waited for, before anything is
    /// asked and every few seconds after.
    pub async fn reconcile(
        &self,
        holds: crate::graph::Holds,
        mut say: impl FnMut(String) + Send + 'static,
    ) -> Result<Vec<crate::pidfile::Swept>, Error> {
        let run_dir = self.stack().run_dir();
        if !self.update(|c| c.m.quiet()) {
            return Err(Error::Failed(
                "not sweeping leftovers: this engine already runs something; sweep before anything starts".into(),
            ));
        }
        doze_os::task::blocking(move || crate::leftovers::sweep(&run_dir, &holds, &mut say))
            .await
            .map_err(|e| Error::Failed(format!("sweeping leftovers: {e}")))
    }
}

/// Stops unit `generation` of `name` in a task of its own: its `stop` steps (bounded), then the signals; then tells the
/// machine it is gone.
pub(crate) fn spawn_stop(e: &Engine, name: String, generation: u64) -> JoinHandle<()> {
    let e = e.clone();
    doze_os::task::spawn(async move {
        let (handle, step) = e.update(|c| {
            if let Some(l) = c.live.get_mut(&name) {
                l.saves.stops();
            }
            let step = c.live.get(&name).map(|l| l.cut.clone());
            (c.handles.get(&generation).cloned(), step)
        });
        // Its `on_ready` may be at work on what is stopped here: that ends first.
        if let Some(step) = step {
            step.quiet(&e).await;
        }
        let mut killed = Vec::new();
        if let Some(h) = handle {
            tracing::info!("reaping \"{name}\"…");
            // In a hurry: no stop steps, no patience, a short grace.
            killed = if e.update(|c| c.m.hurrying()) {
                h.stop(Duration::ZERO, Grace::Exactly(HURRY_GRACE)).await
            } else {
                let patience = stop_steps(&e, &name).await;
                h.stop(patience, Grace::Declared).await
            };
        }
        let words: Vec<String> = killed.iter().map(crate::exec::Killed::words).collect();
        let words = words.join("; ");
        let mut fx = e.update(|c| {
            if let Some(l) = c.live.get_mut(&name) {
                l.killed = Some(words.clone()).filter(|w| !w.is_empty());
            }
            c.handles.remove(&generation);
            c.m.unit_gone(&name, generation, Now::current())
        });
        if !killed.is_empty() {
            // The journal says so: a sleep that ended in a kill is not the clean stop it would otherwise look like.
            let how = format!("killed: {words}");
            for f in &mut fx {
                if let crate::machine::Effect::Journal(ev) = f
                    && ev.kind == crate::events::Kind::Sleep
                    && ev.instance == name
                {
                    ev.detail.clone_from(&how);
                }
            }
        }
        // In the shutdown, its going frees what it needed to be stopped next: this stop ends when those have, so the
        // shutdown that waits for the first ones waits for all (and their journal lines are written by then).
        for w in e.run(fx) {
            let _ = w.await;
        }
    })
}

/// A command's `stop` steps, which should make it exit (then it gets [`STOP_PATIENCE`] to do so); the signals are the
/// fallback.
async fn stop_steps(e: &Engine, name: &str) -> Duration {
    let found = e.update(|c| {
        let l = c.live.get(name)?;
        let (_, stop, at) = l.steps.as_ref()?;
        (!stop.is_empty()).then(|| (stop.clone(), at.clone(), l.log.clone()))
    });
    let Some((stop, at, Some(log))) = found else {
        return Duration::ZERO;
    };
    let ran = steps::run((e, name), (Moment::Stop, &stop), &at, &log, |r| {
        crate::boot::step_event(e, name, r)
    })
    .await;
    match ran {
        Ok(()) => STOP_PATIENCE,
        Err(err) => {
            let err = e.shown(name).text(err.to_string());
            tracing::warn!("stop for \"{name}\" failed, sending signals: {err}");
            Duration::ZERO
        }
    }
}

/// Stops watching `name`'s files: it is not to run (a start watches again).
fn unwatch(c: &mut crate::engine::Core, name: &str) {
    if let Some(l) = c.live.get_mut(name) {
        l.saves.end();
    }
}

/// Reports restart `timer` of `name` due after `delay`.
pub(crate) fn spawn_timer(e: &Engine, name: String, timer: u64, delay: Duration) {
    let e = e.clone();
    doze_os::task::spawn(async move {
        tokio::time::sleep(delay).await;
        let fx = e.update(|c| c.m.restart_due(&name, timer));
        e.run(fx);
    });
}

/// Waits for unit `generation` to end; an exit by itself goes to the machine (a stop reports through its own task).
pub(crate) async fn watch(e: Engine, name: String, generation: u64, handle: Handle) {
    let Ended::Exited { success, text } = handle.ended().await else {
        return;
    };
    let text = e.explained_exit(&name, success, text).await;
    let fx = e.update(|c| {
        let fx =
            c.m.exited(&name, generation, success, &text, Now::current());
        if let Some(l) = c.live.get_mut(&name) {
            l.saves.ended();
        }
        // One that failed is watched on: the next save may be what mends it.
        if c.m.table().state(&name) == Some(State::Reaped)
            && let Some(l) = c.live.get_mut(&name)
        {
            l.saves.stops();
        }
        if !c.m.stopping(&name, generation) {
            c.handles.remove(&generation);
        }
        fx
    });
    e.run(fx);
}
