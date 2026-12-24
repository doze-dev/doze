//! One container for several stacks: each has a part of it that is its own (docs/port/containers/stack-block.md, "One
//! stack's part"). Only the shared stack's daemon has any of this, but for the last four, which are every other stack's.
//!
//! - `store.rs`: who has a part, in `shares.json`, the one record.
//! - `ask.rs`: whose part a record is, and which number is free.
//! - `state.rs`: what is due for a part, as a table.
//! - `inside.rs`: what is asked of the container: which data it has, a command run in it.
//! - `parts.rs`: does what is due.
//! - `planner.rs`: when: each time the container became ready.
//! - `answer.rs`: the control socket's `share.` ops.
//! - `leave.rs`: a newer doze's daemon takes this one's place, when nobody uses it.
//! - `words.rs`: every sentence about a part.
//! - `hidden.rs`: that daemon found, or started, by another stack's.
//! - `using.rs`: what another stack's daemon asks of it, and when.
//! - `again.rs`: that daemon started again by the others after it crashed.
//! - `fresh.rs`: another stack's part of a container reset, and what uses it stopped and woken.

mod again;
mod answer;
mod ask;
mod fresh;
mod hidden;
pub mod inside;
mod leave;
mod parts;
mod planner;
mod state;
mod store;
mod using;
mod words;

pub(crate) use answer::answer;
pub(crate) use fresh::reset;
pub(crate) use leave::{LEAVING, stop};
pub use parts::{Limits, Parts, Sharing};
pub use planner::SharedPlanner;
pub(crate) use using::{Joins, Uses, watch};

use crate::container::ContainerPlanner;
use doze_config::Config;
use std::path::Path;
use std::sync::Arc;

/// The parts of `cfg`'s containers, when it is the shared stack; `containers` are its planners.
pub(crate) fn parts_of(cfg: &Config, containers: &[Arc<ContainerPlanner>]) -> Option<Parts> {
    if !cfg.shared {
        return None;
    }
    let sharing = containers.iter().filter_map(|p| {
        let want = p.want();
        let i = cfg.instance(&want.block)?;
        let (shown, inside) = (
            i.shown.clone(),
            inside::InEngine::new(p.socket().to_owned(), want.container.clone()),
        );
        Some(Sharing {
            container: want.block.clone(),
            image: want.image.clone(),
            per_stack: i.container()?.per_stack.clone(),
            url: i.url.clone(),
            inside: Arc::new(inside),
            shown: doze_engine::stack::Shown::by(move |text| shown.owned(text)),
        })
    });
    Some(Parts::new(
        doze_fs::fs::RealFs,
        Path::new(&cfg.data_dir),
        &cfg.shared_dir(),
        sharing.collect(),
        Limits::default(),
    ))
}

impl crate::Daemon {
    /// The stacks' parts of its containers: this is the shared stack's daemon. Before [`crate::Daemon::serve`] and before
    /// it is cloned.
    #[must_use]
    pub fn with_parts(mut self, parts: Option<Parts>) -> crate::Daemon {
        if let (Some(inner), Some(parts)) = (Arc::get_mut(&mut self.inner), parts) {
            parts.attach(&inner.engine, &inner.door);
            inner.parts = Some(parts);
        }
        self
    }
}
