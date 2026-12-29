//! What is known of each block once a stop is over that did not end everything: for the app and other programs, which say it
//! beside each block (`error.blocks` of `doze down --json`, docs/lifecycle.md).

use crate::left_running::{Stops, Up};
use doze_config::Config;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

/// The least known is the last, and counts where a block has several parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum State {
    #[serde(rename = "stopped")]
    Stopped,
    /// It was seen to run and not seen to stop.
    #[serde(rename = "still runs")]
    StillRuns,
    #[serde(rename = "not known")]
    NotKnown,
}

/// One block, by its name in doze.hcl; one that is not in it any more by its container's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Block {
    pub name: String,
    pub state: State,
}

impl Block {
    /// All of `names` still run.
    pub fn running(names: impl IntoIterator<Item = String>) -> Vec<Block> {
        let state = State::StillRuns;
        names
            .into_iter()
            .map(|name| Block { name, state })
            .collect()
    }
}

/// Of the blocks of `cfg` that are its own and of what else was looked at: `had` was up, each container with its block, and
/// `stops` is how their stop went. `run`: the run folder.
pub(crate) fn blocks(
    run: &Path,
    cfg: Option<&Config>,
    (had, stops, up): (&[(String, String)], &Stops, &Up),
) -> Vec<Block> {
    let own = cfg.into_iter().flat_map(|cfg| &cfg.instances);
    let own = own.filter(|i| i.enabled && i.shared().is_none());
    let mut all: BTreeMap<String, State> = own.map(|i| (i.name.clone(), State::Stopped)).collect();
    let mut is = |name: &str, state: State| {
        let known = all.entry(name.to_owned()).or_insert(state);
        *known = state.max(*known);
    };
    for (container, block) in had {
        is(
            block,
            if stops.ended.contains(container) {
                State::Stopped
            } else {
                State::StillRuns
            },
        );
    }
    // One that is off now is left out, unless it was not seen to stop: by a daemon, or just now.
    let off = |block: &str| {
        cfg.is_some_and(|c| c.instances.iter().any(|i| i.name == block && !i.enabled))
    };
    for name in &up.not_said {
        let block = up.block_of(name);
        if !off(block) || up.noted.contains(name) {
            is(block, State::NotKnown);
        }
    }
    let unproven = doze_engine::leftovers::still_there(run);
    let unsure = up.unsure.iter().map(|(block, _)| block);
    for block in unsure.chain(unproven.iter().map(|(block, _)| block)) {
        is(block, State::NotKnown);
    }
    let all = all.into_iter();
    all.map(|(name, state)| Block { name, state }).collect()
}
