//! What is known of each block after a stop that did not end well: `doze --json status`, asked once, right after it.

use std::path::PathBuf;
use std::time::Duration;

use doze_desk::act::{Cli, Halt};
use doze_desk::still_runs::StillRuns;
use gpui::AsyncApp;

use crate::aside::Aside as _;

/// How long it may take: the stop is not said to be over before.
const WITHIN: Duration = Duration::from_secs(5);

/// What the program says of the stack of the folder; of no block when it does not answer in time.
pub(super) async fn known((cli, dir): (Cli, PathBuf), cx: &mut AsyncApp) -> StillRuns {
    let halt = Halt::default();
    let ask = {
        let halt = halt.clone();
        move || cli.still_runs(&dir, &halt)
    };
    let job = cx.background_executor().aside(ask);
    let limit = cx.background_executor().timer(WITHIN);
    let limit = cx.background_executor().spawn(async move {
        limit.await;
        halt.end();
    });
    let known = job.await;
    drop(limit);
    known
}
