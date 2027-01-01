//! What a page does while something it asked for is read: for a moment it stays as it was (or says nothing, when there
//! was nothing before), and only then says that it reads. Most answers come within that moment, and a word that shows
//! for a frame or two is a flicker.

use std::time::Duration;

use gpui::{Context, Task};

/// How long the page stays as it was.
pub(crate) const HELD: Duration = Duration::from_millis(200);

/// Does `then` to the view once [`HELD`] is over and draws it again. Let go of, it does nothing.
pub(crate) fn after<V: 'static>(cx: &Context<V>, then: impl FnOnce(&mut V) + 'static) -> Task<()> {
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(HELD).await;
        let _ = this.update(cx, |v, cx| {
            then(v);
            cx.notify();
        });
    })
}
