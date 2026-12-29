//! What is known of each block after a stop that left something running: `doze down` says that it did, and
//! `doze --json status`, asked right after it, how each block is without a daemon.

use std::collections::BTreeMap;

use doze_display as words;

use crate::overview::{Decl, Look, Row};

/// What a row says of a block that runs though its stack is down.
pub const STILL_RUNS: &str = "still runs";

/// Each block by its name: the state `doze status` gave it, and what it says of what is left. One that is not in it was
/// not said anything of.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StillRuns(BTreeMap<String, (words::Look, String)>);

impl StillRuns {
    /// What `doze --json status` printed; nothing of any block when it did not answer.
    #[must_use]
    pub fn read(status: Option<&str>) -> StillRuns {
        let (decls, _) = status
            .and_then(|s| crate::overview::parse_status(s).ok())
            .unwrap_or_default();
        StillRuns(decls.into_iter().filter_map(known).collect())
    }

    /// The row of a stopped stack, as what is known of its block. One paused in doze.hcl keeps its look.
    pub(crate) fn row(&self, row: &mut Row) {
        if row.look != Look::STOPPED {
            return;
        }
        let unknown = Look::of(words::Look::Unknown);
        let Some((look, left)) = self.0.get(&row.name) else {
            row.look = unknown;
            return;
        };
        match look {
            words::Look::Stopped => {}
            words::Look::Unknown => row.look = unknown,
            runs => {
                row.look = Look {
                    word: STILL_RUNS,
                    tone: unknown.tone,
                    ..Look::of(*runs)
                }
            }
        }
        if !left.is_empty() {
            row.because.clone_from(left);
        }
    }
}

/// Only what `doze status` says of a stack with no daemon; another state is a daemon's, and says nothing of what is left.
fn known(d: Decl) -> Option<(String, (words::Look, String))> {
    use words::Look as L;
    let said = [L::Stopped, L::Running, L::Stopping, L::Unknown];
    let look = said.into_iter().find(|l| l.word() == d.state)?;
    Some((d.name, (look, d.left)))
}
