//! The line under the lines, the same in both log views (an instance's Logs tab and a container's): whether the end is
//! in view, and when it is not, the one way back to it. A log that streams says it follows; a log read once (a
//! container's, read when the tab opened) says only that the newest line is last, never that more will come.

use gpui::{App, ClickEvent, Div, Window, div, prelude::*, px};

use crate::instance::ui::{copy_link, text};
use crate::theme::{Tokens, ty};

/// The selectors of the toolbar over the lines and of the way back to the end, for tests.
pub(crate) const TOOLBAR: &str = "log-toolbar";
pub(crate) const JUMP: &str = "log-jump";

/// What the line says: `following` (the end in view), `live` (new lines arrive while the view is open).
pub(crate) fn said(following: bool, live: bool) -> (&'static str, Option<&'static str>) {
    match (following, live) {
        (true, true) => ("▼ following · new lines appear at the end", None),
        (true, false) => ("▼ the newest line is last · read when the tab opened", None),
        (false, true) => ("paused · scrolled away from the end", Some("Follow again")),
        (false, false) => ("scrolled away from the end", Some("Jump to latest")),
    }
}

/// The line: what [`said`] says, and the way back to the end when it is out of view.
pub(crate) fn cap(
    t: &Tokens,
    (following, live): (bool, bool),
    jump: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let (words, link) = said(following, live);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.))
        .h(px(32.))
        .px(px(12.))
        .border_t_1()
        .border_color(t.line)
        .text_size(px(ty::SM))
        .text_color(t.dim)
        .child(text(words))
        .child(div().flex_1())
        .children(link.map(|l| {
            copy_link(t, "follow-again", l)
                .debug_selector(|| JUMP.to_owned())
                .on_click(jump)
        }))
}

#[cfg(test)]
mod tests {
    use super::said;

    /// A log read once never says new lines will appear.
    #[test]
    fn only_a_live_log_says_it_follows() {
        assert!(said(true, true).0.contains("following"));
        assert!(!said(true, false).0.contains("following"));
        assert!(!said(true, false).0.contains("new lines"));
        assert_eq!(said(true, true).1, None);
        assert_eq!(said(false, true).1, Some("Follow again"));
        assert_eq!(said(false, false).1, Some("Jump to latest"));
    }
}
