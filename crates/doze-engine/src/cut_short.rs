//! A `setup` or `on_ready` step, or a hook of a module's plan, whose start is given up while it runs: it may be halfway through a change to a database, so
//! it is asked to stop and has the instance's own time for it, as a process has. What the step works on is stopped after it.

use crate::engine::Engine;
use crate::pidfile::Recorded;
use doze_os::tree::{Stop, Stopped, Tree};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// Where such a step is found; one for each instance.
#[derive(Debug)]
pub struct CutShort {
    left: Mutex<Option<Running>>,
    /// A step runs, or is left here.
    busy: watch::Sender<bool>,
}

impl Default for CutShort {
    fn default() -> CutShort {
        CutShort {
            left: Mutex::default(),
            busy: watch::Sender::new(false),
        }
    }
}

#[derive(Debug)]
struct Running {
    tree: Tree,
    _recorded: Option<Recorded>,
    pumps: Vec<JoinHandle<()>>,
}

/// A step that runs: dropped before [`Step::over`], it is left to be stopped, or is killed when nobody would.
#[derive(Debug)]
pub(crate) struct Step<'a> {
    run: Option<Running>,
    to: Option<&'a CutShort>,
}

impl<'a> Step<'a> {
    pub(crate) fn new(
        tree: Tree,
        recorded: Option<Recorded>,
        pumps: Vec<JoinHandle<()>>,
        to: Option<&'a CutShort>,
    ) -> Step<'a> {
        if let Some(to) = to {
            to.busy.send_replace(true);
        }
        let run = Some(Running {
            tree,
            _recorded: recorded,
            pumps,
        });
        Step { run, to }
    }

    pub(crate) fn tree(&mut self) -> Option<&mut Tree> {
        self.run.as_mut().map(|r| &mut r.tree)
    }

    /// It ended. What it printed last reaches the log before this returns.
    pub(crate) async fn over(mut self) {
        if let Some(run) = self.run.take() {
            if let Some(to) = self.to {
                to.busy.send_replace(false);
            }
            crate::logs::drain(run.pumps).await;
        }
    }
}

impl Drop for Step<'_> {
    fn drop(&mut self) {
        if let (Some(run), Some(to)) = (self.run.take(), self.to) {
            *to.left.lock().unwrap_or_else(PoisonError::into_inner) = Some(run);
        }
    }
}

impl CutShort {
    /// A step is about to run: from here on [`CutShort::quiet`] waits, also while its program is only being started.
    pub(crate) fn begins(&self) {
        self.busy.send_replace(true);
    }

    /// The step that began has ended, or never ran.
    pub(crate) fn ended(&self) {
        self.busy.send_replace(false);
    }

    fn take(&self) -> Option<Running> {
        self.left
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// The step left here, if any, is killed: what it worked on is gone.
    pub(crate) fn kill(&self) {
        drop(self.take());
        self.busy.send_replace(false);
    }

    /// The step of `name` left here, if any, is asked to stop, and killed `grace` later, or soon after a person is in a hurry.
    pub(crate) async fn stop(&self, e: &Engine, name: &str, grace: Duration) {
        if let Some(mut run) = self.take() {
            let hurried = async {
                in_a_hurry(e).await;
                tokio::time::sleep(crate::stop::HURRY_GRACE).await;
            };
            let how = Stop::Terminate;
            let stopped = tokio::select! {
                stopped = run.tree.stop(&how, grace) => Some(stopped),
                () = hurried => None,
            };
            if !matches!(stopped, Some(Ok(Stopped::Graceful(_)))) {
                tracing::warn!("a step of \"{name}\" did not stop when asked, and was killed");
                let _ = run.tree.kill();
            }
            crate::logs::drain(run.pumps).await;
        }
        self.busy.send_replace(false);
    }

    /// Comes back once no step runs, or a person is in a hurry.
    pub(crate) async fn quiet(&self, e: &Engine) {
        let mut busy = self.busy.subscribe();
        tokio::select! {
            _ = busy.wait_for(|b| !*b) => {}
            () = in_a_hurry(e) => {}
        }
    }
}

async fn in_a_hurry(e: &Engine) {
    while !e.update(|c| c.m.hurrying()) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
