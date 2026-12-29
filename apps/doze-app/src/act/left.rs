//! What is known of each block after a stop that did not end well: `doze --json status`, asked right after it, and again at
//! rising gaps until nothing is left: somebody may end it elsewhere, or it ends late.

use std::path::PathBuf;
use std::time::Duration;

use doze_desk::StackKey;
use doze_desk::act::{Cli, Halt};
use doze_desk::still_runs::StillRuns;
use gpui::{AsyncApp, Context, WeakEntity};

use super::Acts;
use crate::aside::Aside as _;

/// How long it may take: the stop is not said to be over before.
const WITHIN: Duration = Duration::from_secs(5);

/// The first gap, doubled up to the last.
const FIRST: Duration = Duration::from_secs(2);
const LAST: Duration = Duration::from_secs(30);

/// Ends what still runs when nobody waits for it any more.
struct Ends(Halt);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// What the program says of the stack of the folder; of no block when it does not answer in time.
pub(super) async fn known(
    (cli, dir, key): (Cli, PathBuf, StackKey),
    cx: &mut AsyncApp,
) -> StillRuns {
    let halt = Halt::default();
    let _ends = Ends(halt.clone());
    let ask = {
        let halt = halt.clone();
        move || cli.still_runs((&dir, &key), &halt)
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

impl Acts {
    /// Looks at the stack `k` again after `gap`, and then at rising ones, for as long as something of it is left.
    pub(super) fn look_again(&mut self, k: &StackKey, gap: Duration, cx: &mut Context<Self>) {
        let key = k.clone();
        let looks = cx.spawn(async move |this: WeakEntity<Acts>, cx: &mut AsyncApp| {
            let mut gap = gap;
            loop {
                cx.background_executor().timer(gap).await;
                let Ok(Some(asks)) = this.update(cx, |a, _| a.left_of(&key)) else {
                    return;
                };
                let left = known(asks, cx).await;
                if !matches!(this.update(cx, |a, cx| a.looked(&key, left, cx)), Ok(true)) {
                    return;
                }
                gap = (gap * 2).clamp(FIRST, LAST);
            }
        });
        self.looks.insert(k.clone(), looks);
    }

    /// The first look after the one that ended the stop.
    pub(super) fn look_soon(&mut self, k: &StackKey, cx: &mut Context<Self>) {
        self.look_again(k, FIRST, cx);
    }

    /// The window shows again: looks at once.
    pub(crate) fn look_now(&mut self, cx: &mut Context<Self>) {
        let held = |k: &StackKey| self.left_of(k).is_some();
        let keys: Vec<StackKey> = self.looks.keys().filter(|k| held(k)).cloned().collect();
        self.looks.retain(|k, _| keys.contains(k));
        for k in keys {
            self.look_again(&k, Duration::ZERO, cx);
        }
    }

    /// Whom to ask of the stack `k`, while something of it is left.
    fn left_of(&self, k: &StackKey) -> Option<(Cli, PathBuf, StackKey)> {
        let st = self.hub.stack(k)?;
        (!st.running && st.still_runs.is_some())
            .then(|| self.cli.clone())
            .flatten()
            .map(|cli| (cli, PathBuf::from(&st.dir), k.clone()))
    }

    /// Takes in what doze said; whether something is still left.
    fn looked(&mut self, k: &StackKey, left: StillRuns, cx: &mut Context<Self>) -> bool {
        if self.left_of(k).is_none() {
            return false;
        }
        if left.nothing_left() {
            self.hub.forget_still_runs(k);
            self.forget_stopped(cx);
            return false;
        }
        // No answer changes nothing of what is known.
        if !left.is_empty() {
            self.hub.set_still_runs(k, left);
        }
        true
    }

    /// Puts away what is said of stops that left something running, of each stack that has nothing left or runs again.
    pub(crate) fn forget_stopped(&mut self, cx: &mut Context<Self>) {
        let hub = &self.hub;
        let before = self.failed.len();
        self.failed
            .retain(|k, f| !f.leaves_some || hub.stack(k).is_some_and(|s| s.still_runs.is_some()));
        if self.failed.len() != before {
            cx.notify();
        }
    }
}
