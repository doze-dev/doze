//! One entry of a ⋯ menu: the stacks' menu and a container row's both draw theirs with it.

use gpui::{AnyElement, Context, div, prelude::*, px};

use crate::kit::s;
use crate::theme::{Tokens, ty};
use crate::widgets::{Mono as _, kbd_plain};

/// What one entry of a ⋯ menu says: its title, a dim line under it, its key, whether it can be chosen now, and
/// whether the line under is a path (in the mono face).
pub(crate) struct Entry<'a> {
    pub(crate) title: &'a str,
    pub(crate) sub: &'a str,
    pub(crate) key: &'a str,
    pub(crate) on: bool,
    pub(crate) mono: bool,
}

/// One entry of a ⋯ menu (Go `.pop` items): a click does `act` and goes no further; one that cannot be chosen now
/// is dimmed and does nothing.
pub(crate) fn entry<V: 'static>(
    t: &Tokens,
    id: impl Into<gpui::ElementId>,
    e: &Entry<'_>,
    cx: &mut Context<V>,
    act: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> AnyElement {
    let sub = div()
        .text_size(px(ty::XS))
        .text_color(t.dim)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .when(e.mono, |d| d.mono_face())
        .child(s(e.sub));
    let title = div()
        .font_weight(ty::SEMIBOLD)
        .text_color(if e.on { t.bright } else { t.dim })
        .child(s(e.title));
    let el = div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(10.))
        .min_h(px(34.))
        .px(px(10.))
        .py(px(4.))
        .rounded(px(7.))
        .text_size(px(ty::SM_UP))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .line_height(px(ty::LH_15))
                .child(title)
                .when(!e.sub.is_empty(), |d| d.child(sub)),
        )
        .when(!e.key.is_empty(), |d| {
            d.child(kbd_plain(e.key, ty::XS, t.dim, ty::MEDIUM))
        });
    if !e.on {
        return el.text_color(t.dim).into_any_element();
    }
    el.cursor_pointer()
        .hover(|d| d.bg(t.pick))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            act(this, cx);
        }))
        .into_any_element()
}
