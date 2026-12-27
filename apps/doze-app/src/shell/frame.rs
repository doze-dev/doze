//! The window's own frame, where the desktop draws none. macOS has its traffic lights, and most Linux desktops put a
//! title bar on a window; GNOME on Wayland leaves both the buttons and the edges to the app, and without them a window can be
//! neither closed nor resized with the pointer. There the title bar gets minimise, maximise and close, and the edges
//! take hold.

use gpui::{
    AnyElement, CursorStyle, Decorations, IntoElement, MouseButton, ResizeEdge, Window, div,
    prelude::*, px,
};

use crate::actions::CloseWindow;
use crate::theme::Tokens;
use crate::widgets::icon;

/// How deep into the window an edge takes hold.
const EDGE: f32 = 5.;
/// How far along the edges a corner does.
const CORNER: f32 = 14.;

/// The room the title bar leaves on its left: the traffic lights' on a Mac, none elsewhere.
pub(super) const LEFT: f32 = if cfg!(target_os = "macos") { 86. } else { 14. };

/// Whether the desktop leaves the frame to the app.
pub(super) fn is_ours(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. })
}

/// Minimise, maximise and close, at the title bar's right end.
pub(super) fn controls(t: &Tokens) -> AnyElement {
    let button = |id: &'static str| {
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(7.))
            .cursor_pointer()
            .hover(|s| s.bg(t.sel))
            .occlude()
    };
    div()
        .flex()
        .flex_none()
        .mb(px(7.))
        .child(
            button("minimise")
                .child(div().w(px(10.)).h(px(1.5)).bg(t.dim))
                .on_click(|_, window, _| window.minimize_window()),
        )
        .child(
            button("maximise")
                .child(
                    div()
                        .size(px(10.))
                        .rounded(px(1.5))
                        .border(px(1.5))
                        .border_color(t.dim),
                )
                .on_click(|_, window, _| window.zoom_window()),
        )
        .child(
            button("close")
                .child(icon("icons/close.svg", 14., t.dim))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(CloseWindow), cx)),
        )
        .into_any_element()
}

/// The four edges and four corners, over everything, each starting a resize when pressed. None on a window that fills
/// its screen.
pub(super) fn edges(window: &Window) -> Vec<AnyElement> {
    if !is_ours(window) || window.is_maximized() || window.is_fullscreen() {
        return Vec::new();
    }
    use ResizeEdge::{Bottom, BottomLeft, BottomRight, Left, Right, Top, TopLeft, TopRight};
    // The corners last: they lie over the ends of the edges.
    [
        Top,
        Bottom,
        Left,
        Right,
        TopLeft,
        TopRight,
        BottomLeft,
        BottomRight,
    ]
    .into_iter()
    .map(edge)
    .collect()
}

fn edge(at: ResizeEdge) -> AnyElement {
    use ResizeEdge::{Bottom, BottomLeft, BottomRight, Left, Right, Top, TopLeft, TopRight};
    let d = div().absolute().occlude();
    let (d, cursor) = match at {
        Top => (
            d.top_0().left_0().right_0().h(px(EDGE)),
            CursorStyle::ResizeUpDown,
        ),
        Bottom => (
            d.bottom_0().left_0().right_0().h(px(EDGE)),
            CursorStyle::ResizeUpDown,
        ),
        Left => (
            d.left_0().top_0().bottom_0().w(px(EDGE)),
            CursorStyle::ResizeLeftRight,
        ),
        Right => (
            d.right_0().top_0().bottom_0().w(px(EDGE)),
            CursorStyle::ResizeLeftRight,
        ),
        TopLeft => (d.top_0().left_0(), CursorStyle::ResizeUpLeftDownRight),
        TopRight => (d.top_0().right_0(), CursorStyle::ResizeUpRightDownLeft),
        BottomLeft => (d.bottom_0().left_0(), CursorStyle::ResizeUpRightDownLeft),
        BottomRight => (d.bottom_0().right_0(), CursorStyle::ResizeUpLeftDownRight),
    };
    let corner = matches!(at, TopLeft | TopRight | BottomLeft | BottomRight);
    d.when(corner, |d| d.size(px(CORNER)))
        .cursor(cursor)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            window.start_window_resize(at);
        })
        .into_any_element()
}
