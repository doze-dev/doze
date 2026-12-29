//! Ending a stack's action on the way: Down while it starts ("Stop starting"), and "Stop it now" while a stop does not
//! come to an end. The command that runs is ended, and what was asked instead runs once it has.

use std::time::Duration;

use doze_desk::StackKey;
use doze_desk::act::{Busy, StackAction};
use gpui::Context;

use super::Acts;

/// How long a stop runs before the page offers to end it without waiting.
pub(crate) const LONG_STOP: Duration = Duration::from_secs(10);

/// How often a start under way is heard for what it is at.
const HEAR_EVERY: Duration = Duration::from_millis(300);

/// Whether `action` ends the one that has the stack `busy`; any other waits its turn.
pub(super) fn cuts(action: &StackAction, busy: Busy) -> bool {
    match action {
        StackAction::Down => busy.heading_up(),
        StackAction::DownNow => busy != Busy::Removing,
        _ => false,
    }
}

impl Acts {
    /// Ends what runs for `key` and keeps `action` for when it has. The page says "Stopping…" from here on.
    pub(super) fn cut(&mut self, key: &StackKey, action: StackAction, cx: &mut Context<Self>) {
        let Some(halt) = self.halts.get(key) else {
            return;
        };
        halt.end();
        self.busy.insert(key.clone(), action.busy());
        self.begun
            .insert(key.clone(), (std::time::Instant::now(), Vec::new()));
        self.instead.insert(key.clone(), action);
        self.show_after(LONG_STOP, cx);
        cx.notify();
    }

    /// What the action on `key` said last of what it is at; empty until it did.
    pub(crate) fn says(&self, key: &StackKey) -> String {
        self.halts
            .get(key)
            .and_then(doze_desk::act::Halt::says)
            .unwrap_or_default()
    }

    /// Draws again when the action on `key` says what it is at, for as long as it runs.
    pub(super) fn listen(&self, key: &StackKey, cx: &Context<Self>) {
        let (key, mut last) = (key.clone(), String::new());
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(HEAR_EVERY).await;
                let more = this.update(cx, |a, cx| {
                    let says = a.says(&key);
                    if says != last {
                        last = says;
                        cx.notify();
                    }
                    a.busy.contains_key(&key)
                });
                if !matches!(more, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    /// The stop of `key` has run for so long that ending it without waiting is offered.
    pub(crate) fn stops_long(&self, key: &StackKey) -> bool {
        self.busy_of(key) == Some(Busy::Stopping)
            && (self.begun.get(key)).is_some_and(|(at, _)| at.elapsed() >= LONG_STOP)
    }

    /// As if the action on `key` had begun `by` earlier (a shot, a test).
    #[cfg(feature = "capture")]
    pub(crate) fn age(&mut self, key: &StackKey, by: Duration, cx: &mut Context<Self>) {
        if let Some((at, _)) = self.begun.get_mut(key) {
            *at = at.checked_sub(by).unwrap_or(*at);
        }
        cx.notify();
    }

    /// Draws again after `wait`, once: what an action under way shows depends on how long it has been.
    pub(super) fn show_after(&self, wait: Duration, cx: &Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
}
