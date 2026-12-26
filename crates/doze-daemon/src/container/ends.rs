//! The end of a container that the daemon decides on by itself (its instance was taken out of the run, the engine has it
//! up and the stack does not), kept apart from the container's next start. The engine is told which container by its
//! name, so an end that comes late is the end of whatever has that name by then: "stopped by doze stack while it was
//! starting".
//!
//! - A start waits for an end that is under way.
//! - An end that had to wait is judged once more: it is left out when the instance is to run by then, and when the
//!   container is another planner's by then, because its settings changed.
//! - One whose settings changed does nothing more to the container, its image still on the way or not, and the next one
//!   begins once what it was doing is over.

use super::ContainerPlanner;
use std::sync::atomic::Ordering;

impl ContainerPlanner {
    /// Does `end` to the container, unless it is not `wanted` any more when its turn comes. Begun, it goes on when nobody
    /// waits for it any more, and so does its turn.
    ///
    /// # Errors
    /// What `end` says.
    pub(super) async fn end(
        &self,
        wanted: impl Fn() -> bool,
        end: impl FnOnce(&ContainerPlanner) -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        let turn = self.ends.clone().lock_owned().await;
        if self.is_replaced() || !wanted() {
            return Ok(());
        }
        let me = self.clone();
        doze_os::task::blocking(move || {
            let _turn = turn;
            end(&me)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Comes back once no end of the container is under way. One that is decided on after a start began sees that.
    pub(super) async fn no_end_under_way(&self) {
        drop(self.ends.lock().await);
    }

    /// From now on it is not the one that has the container.
    pub(super) fn replace(&self) {
        self.replaced.store(true, Ordering::SeqCst);
    }

    pub(super) fn is_replaced(&self) -> bool {
        self.replaced.load(Ordering::SeqCst)
    }

    /// Comes back once nothing that it was still doing to the container is under way.
    pub(crate) async fn is_done(&self) {
        self.no_end_under_way().await;
        let work = self.work.clone();
        let _ = doze_os::task::blocking(move || drop(crate::lock(&work))).await;
    }
}
