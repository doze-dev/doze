//! What the app says (Go `components/toasts.tsx`): toasts at the bottom right, at most five; a success goes after 4 s,
//! a failure stays 12 s or until dismissed, with "All" for the Recent popover. Recent (Go's Recent page, made an
//! overlay) opens over the toast stack, anchored to it: the last twenty lines, newest first. Each toast
//! rises in (220 ms); none moves while the system reduces motion. It redraws only when what was said changes.

use std::time::SystemTime;

use doze_desk::act::{Notice, Toast};
use gpui::{
    AnimationExt as _, AnyElement, Context, Entity, IntoElement, Render, SharedString, Window, div,
    prelude::*, px,
};

use crate::act::Acts;
use crate::kit::s;
use crate::theme::{Motion, Tokens, tokens, ty};
use crate::widgets::{Mono as _, UI_FAMILY, icon, kbd_plain};

/// The toast stack and the Recent popover.
pub(crate) struct ToastsView {
    acts: Entity<Acts>,
}

impl ToastsView {
    pub(crate) fn new(acts: Entity<Acts>, cx: &mut Context<Self>) -> ToastsView {
        cx.observe(&acts, |_, _, cx| cx.notify()).detach();
        ToastsView { acts }
    }
}

/// A clock time, as the Recent lines show it.
fn clock(at: SystemTime) -> String {
    let local: chrono::DateTime<chrono::Local> = at.into();
    local.format("%H:%M:%S").to_string()
}

fn toast(t: &Tokens, x: &Toast, motion: Motion, cx: &mut Context<ToastsView>) -> AnyElement {
    let (id, bad) = (x.id, x.notice.bad);
    // Green says that it is done.
    let calm = if x.notice.goes_on { t.cool } else { t.good };
    let mut el =
        div()
            .id(("toast", id))
            .flex()
            .items_center()
            .gap(px(10.))
            // One width for every toast, so a stack of them lines up (the design pass, 2026-11-19).
            .w(px(420.))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(if bad { t.bad } else { t.line2 })
            .bg(t.panel)
            .shadow(super::shadow(t))
            .child(div().size(px(10.)).flex_none().rounded_full().bg(if bad {
                t.bad
            } else {
                calm
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(ty::SEMIBOLD)
                    .text_color(t.bright)
                    // A failure keeps a line more, so its fix shows whole; "All" has every word.
                    .line_clamp(if bad { 4 } else { 3 })
                    .child(s(&x.notice.text)),
            );
    if bad {
        let all = div()
            .id(("toast-all", id))
            .flex_none()
            .h(px(24.))
            .px(px(8.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .text_size(px(ty::SM))
            .text_color(t.dim)
            .cursor_pointer()
            .hover(|d| d.text_color(t.bright).bg(t.sel))
            .child("All")
            .on_click(
                cx.listener(|this, _, _, cx| this.acts.update(cx, |a, cx| a.toggle_recent(cx))),
            );
        let close = close_x(t, ("toast-x", id).into(), cx, move |this, cx| {
            this.acts.update(cx, |a, cx| a.dismiss(id, cx));
        });
        el = el.child(all).child(close);
    }
    if !motion.moves() {
        return el.into_any_element();
    }
    // Go `.toast`: `rise`, 220 ms from 8 px below.
    el.with_animation(
        SharedString::from(format!("toast-in-{id}")),
        crate::motion::go_anim(220),
        move |d, p| d.relative().opacity(p).top(px(8.0 * (1.0 - p))),
    )
    .into_any_element()
}

fn line(t: &Tokens, n: &Notice) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(px(10.))
        .px(px(14.))
        .py(px(6.))
        .border_t_1()
        .border_color(t.line)
        .text_size(px(ty::SM))
        .child(
            div()
                .w(px(58.))
                .flex_none()
                .mono_face()
                .text_size(px(ty::XS_UP))
                .text_color(t.dim)
                .child(clock(n.at)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(if n.bad { t.bad } else { t.text })
                .child(if n.bad {
                    format!("✗ {}", n.text)
                } else {
                    n.text.clone()
                }),
        )
        .into_any_element()
}

/// The Recent popover.
fn recent(t: &Tokens, lines: &[Notice], cx: &mut Context<ToastsView>) -> AnyElement {
    let head = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(14.))
        .py(px(10.))
        .child(
            div()
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .child("Recent messages"),
        )
        .child(
            div()
                .flex_1()
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child("the last 20 · from ⌘K › recent messages"),
        )
        .child(kbd_plain("esc", ty::XS, t.dim, ty::MEDIUM))
        .child(close_x(t, "recent-x".into(), cx, |this, cx| {
            this.acts.update(cx, |a, cx| a.toggle_recent(cx));
        }));
    let body: Vec<AnyElement> = if lines.is_empty() {
        vec![
            div()
                .px(px(14.))
                .py(px(8.))
                .border_t_1()
                .border_color(t.line)
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .italic()
                .child("nothing has been said yet")
                .into_any_element(),
        ]
    } else {
        lines.iter().map(|n| line(t, n)).collect()
    };
    div()
        .id("recent")
        .w(px(460.))
        .max_h(px(420.))
        .flex()
        .flex_col()
        .rounded(px(10.))
        .border_1()
        .border_color(t.line2)
        .bg(t.panel)
        .shadow(super::shadow(t))
        .occlude()
        .child(head)
        .child(
            div()
                .id("recent-lines")
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .children(body),
        )
        // Go `.pop`: `settle`, 160 ms.
        .map(|d| crate::motion::settle("recent-in", d, 160))
}

impl Render for ToastsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let motion = Motion::of(cx);
        let (toasts, open, lines) = {
            let a = self.acts.read(cx);
            let lines: Vec<Notice> = if a.recent {
                a.notices.recent().cloned().collect()
            } else {
                Vec::new()
            };
            (a.notices.toasts().to_vec(), a.recent, lines)
        };
        if toasts.is_empty() && !open {
            return div().into_any_element();
        }
        let mut stack = div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(8.))
            .font_family(UI_FAMILY)
            .text_size(px(ty::BASE))
            .line_height(px(ty::LH_19));
        if open {
            stack = stack.child(recent(&t, &lines, cx));
        }
        stack
            .children(toasts.iter().map(|x| toast(&t, x, motion, cx)))
            .into_any_element()
    }
}

/// A small × that does `then`.
fn close_x(
    t: &Tokens,
    id: gpui::ElementId,
    cx: &mut Context<ToastsView>,
    then: impl Fn(&mut ToastsView, &mut Context<ToastsView>) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(22.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|d| d.bg(t.sel))
        .child(icon("icons/close.svg", 12., t.dim))
        .on_click(cx.listener(move |this, _, _, cx| then(this, cx)))
}
