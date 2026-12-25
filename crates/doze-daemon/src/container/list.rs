//! The containers a daemon runs, as they are now: those of doze.hcl from the start, and in the daemon of the shared
//! containers one more each time a project asks for an image nobody had yet. Everybody who looks at them all (the views,
//! the follower, a sleep of everything, the daemon's end) looks here, so none is ever left out of one of them.

use super::ContainerPlanner;
use std::sync::Arc;
use tokio::sync::watch;

type All = Arc<Vec<Arc<ContainerPlanner>>>;

/// The one list. Copies are the same one.
#[derive(Debug, Clone, Default)]
pub struct Containers(Arc<watch::Sender<All>>);

impl Containers {
    #[must_use]
    pub fn new(all: Vec<Arc<ContainerPlanner>>) -> Containers {
        Containers(Arc::new(watch::Sender::new(Arc::new(all))))
    }

    /// They, now.
    #[must_use]
    pub fn now(&self) -> All {
        self.0.borrow().clone()
    }

    /// The one of the block `block`.
    #[must_use]
    pub fn of_block(&self, block: &str) -> Option<Arc<ContainerPlanner>> {
        let all = self.now();
        all.iter().find(|p| p.want.block == block).cloned()
    }

    /// The one the engine calls `name`.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<Arc<ContainerPlanner>> {
        let all = self.now();
        all.iter().find(|p| p.want.container == name).cloned()
    }

    /// One more, in the place of one of the same block.
    pub fn add(&self, one: Arc<ContainerPlanner>) {
        self.0.send_modify(|all| {
            let mut next = without(all, &one.want.block);
            next.push(one);
            *all = Arc::new(next);
        });
    }

    /// One fewer.
    pub fn remove(&self, block: &str) {
        self.0
            .send_modify(|all| *all = Arc::new(without(all, block)));
    }

    /// Told each time one is added or removed.
    pub fn changes(&self) -> watch::Receiver<All> {
        self.0.subscribe()
    }

    /// Comes back once there is one: until then nothing about containers is worth a thread or a wakeup.
    pub async fn any(&self) {
        let mut all = self.changes();
        if all.wait_for(|all| !all.is_empty()).await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

fn without(all: &All, block: &str) -> Vec<Arc<ContainerPlanner>> {
    all.iter()
        .filter(|p| p.want.block != block)
        .cloned()
        .collect()
}
