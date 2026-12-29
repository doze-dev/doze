//! Why a container stopped, on its page: the cause in plain words, the log line that shows it, and the fix to copy or
//! the next step (`doze_containers_view::why`). Its row says the cause in a few words (`doze_desk::containers::why`).
//!
//! The lines are read once per stop of each container that failed, from the log the engine keeps (wakes nothing),
//! off the UI thread.

use doze_containers_view::why::Why;
use doze_desk::containers::EngineState;
use doze_desk::containers::logs::LogRead;
use doze_desk::containers::why as words;
use gpui::{Context, SharedString, div, prelude::*, px};

use super::{ContainersView, PageTab};
use crate::aside::Aside as _;
use crate::instance::ui::copy_link;
use crate::kit::{flip_copied, mono, s, says_copied};
use crate::theme::{Tokens, mix, ty};
use crate::widgets::dot;

/// Reads the last lines of each container in `state` that failed and was not read for this stop.
pub(super) fn watch(v: &mut ContainersView, state: &EngineState, cx: &mut Context<ContainersView>) {
    for (name, key) in words::wanted(state, &v.tails) {
        // Marked as asked at once, so one stop is read once; the lines read before stay until the new ones come.
        v.tails
            .entry(name.clone())
            .and_modify(|(k, _)| k.clone_from(&key))
            .or_insert_with(|| (key.clone(), None));
        let hub = v.hub.clone();
        cx.spawn(async move |this, cx| {
            let who = name.clone();
            let lines = cx
                .background_executor()
                .aside(move || hub.container_log(&who, words::TAIL))
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some((k, kept)) = v.tails.get_mut(&name)
                    && *k == key
                {
                    // The lines of the stop before stay when these could not be read.
                    if lines.is_ok() || kept.is_none() {
                        *kept = Some(LogRead::of(lines));
                    }
                    v.refresh(cx);
                }
            });
        })
        .detach();
    }
}

/// The panel at the head of the Overview of a container that failed; nothing for one that did not.
pub(super) fn panel(
    t: &Tokens,
    v: &ContainersView,
    name: &str,
    cx: &mut Context<ContainersView>,
) -> Option<gpui::Div> {
    let page_log = match &v.log {
        Some((who, read)) if who == name => Some(read),
        _ => None,
    };
    let w = words::page(&v.state, name, &v.tails, page_log)?;
    Some(
        div()
            .debug_selector(|| "ct-why".to_owned())
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(px(16.))
            .py(px(14.))
            .rounded(px(10.))
            .border_1()
            .border_color(mix(t.bad, t.panel, 50.))
            .bg(mix(t.bad, t.panel, 6.))
            .child(head(t, &w))
            .child(quote(t, &w))
            .children(fixes(t, &w, cx))
            .children(w.then.as_ref().map(|then| {
                div()
                    .text_size(px(ty::SM_UP))
                    .text_color(t.text)
                    .child(s(then))
            }))
            .child(
                copy_link(t, "ct-why-log", "Show full log")
                    .on_click(cx.listener(|v, _, _, cx| v.set_tab(PageTab::Logs, cx))),
            ),
    )
}

fn head(t: &Tokens, w: &Why) -> gpui::Div {
    div()
        .flex()
        .items_start()
        .gap(px(10.))
        .child(div().mt(px(5.)).flex_none().child(dot(t.bad)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(ty::MD))
                        .font_weight(ty::SEMIBOLD)
                        .text_color(t.bright)
                        .child(s(&w.title)),
                )
                .when(!w.ended.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(ty::SM))
                            .text_color(t.dim)
                            .child(s(&w.ended)),
                    )
                }),
        )
}

/// The lines that show it, in a well, and where they are from.
fn quote(t: &Tokens, w: &Why) -> gpui::Div {
    if w.quote.is_empty() {
        return div()
            .text_size(px(ty::SM))
            .text_color(t.dim)
            .child(s(w.from));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(8.))
                .bg(t.well)
                .children(w.quote.iter().map(|l| {
                    mono(l.clone(), ty::SM, t.text)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                })),
        )
        .child(
            div()
                .text_size(px(ty::XS))
                .text_color(t.dim)
                .child(s(w.from)),
        )
}

/// Each fix: what it is, then its line with Copy.
fn fixes(t: &Tokens, w: &Why, cx: &mut Context<ContainersView>) -> Vec<gpui::Div> {
    w.fixes
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let id = format!("ct-why-fix-{i}");
            let copied = says_copied(&id, cx);
            let (line, weak) = (f.line.clone(), cx.entity().downgrade());
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(ty::SM_UP))
                        .text_color(t.text)
                        .child(s(&f.says)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(
                            mono(f.line.clone(), ty::SM_UP, t.bright)
                                .min_w_0()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis(),
                        )
                        .child(
                            copy_link(
                                t,
                                SharedString::from(id.clone()),
                                if copied { "Copied" } else { "Copy" },
                            )
                            .on_click(move |_, _, cx| {
                                crate::outward::copy(cx, &line);
                                let id = id.clone();
                                let _ = weak.update(cx, |_, cx| flip_copied(id, cx));
                            }),
                        ),
                )
        })
        .collect()
}
