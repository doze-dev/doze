//! Storyboard app-08: the images (what each holds alone and shares, when it was pulled, what uses it; one built for
//! another architecture "runs translated"), the clean-up a dry run priced before the button, and the volumes.

use doze_containers_view::shelf::VolumeLine;
use doze_desk::containers::ImagesPage;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::{ContainersView, parts};
use crate::instance::ui::{button, card};
use crate::kit::{mono, s};
use crate::theme::{Tokens, ty};

const IMAGE_COLS: [(&str, Option<f32>); 6] = [
    ("Image", None),
    ("Built for", Some(170.)),
    ("Own", Some(80.)),
    ("Shared", Some(80.)),
    ("Pulled", Some(110.)),
    ("Used by", Some(160.)),
];

fn text(t: &Tokens, words: &str, dim: bool) -> AnyElement {
    div()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .text_color(if dim { t.dim } else { t.text })
        .child(s(words))
        .into_any_element()
}

fn figure(t: &Tokens, words: &str, dim: bool) -> AnyElement {
    div()
        .font_features(ty::tabular())
        .text_color(if dim { t.dim } else { t.text })
        .child(s(words))
        .into_any_element()
}

fn used_by(t: &Tokens, used: &[String]) -> AnyElement {
    if used.is_empty() {
        text(t, "nothing", true)
    } else {
        text(t, &used.join(", "), false)
    }
}

/// The Images page.
pub(super) fn images(
    t: &Tokens,
    p: &ImagesPage,
    cx: &mut Context<ContainersView>,
) -> impl IntoElement {
    let widths: Vec<Option<f32>> = IMAGE_COLS.iter().map(|c| c.1).collect();
    let rows = p
        .rows
        .iter()
        .map(|r| {
            let built = div()
                .whitespace_nowrap()
                .text_color(if r.translated { t.warn } else { t.text })
                .child(s(&r.built_for))
                .into_any_element();
            let cells = vec![
                mono(r.name.clone(), ty::SM_UP, t.bright).into_any_element(),
                built,
                figure(t, &r.own, false),
                figure(t, &r.shared, true),
                text(t, &r.pulled, true),
                used_by(t, &r.used_by),
            ];
            parts::table_row(t, cells.into_iter().zip(widths.iter().copied()).collect())
        })
        .collect();
    let mut out = div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(parts::head(t, "Images", &p.summary, Vec::new()))
        .child(parts::table(t, parts::table_head(t, &IMAGE_COLS), rows));
    if let Some(c) = &p.clean {
        out = out.child(
            card(t)
                .flex_row()
                .items_center()
                .gap(px(14.))
                .child(
                    div()
                        .text_size(px(ty::MD_UP))
                        .font_weight(ty::HEADING)
                        .text_color(t.bright)
                        .child("Clean up"),
                )
                .child(div().flex_1().child(s(&c.sentence)))
                .child(
                    button(t, "ct-clean", &c.label, "", false)
                        .debug_selector(|| "ct-clean".into())
                        .when(c.busy, |b| b.opacity(0.6).cursor_default())
                        .on_click(cx.listener(|v, _, _, cx| v.clean(cx))),
                ),
        );
    }
    out
}

const VOLUME_COLS: [(&str, Option<f32>); 4] = [
    ("Volume", None),
    ("Size", Some(100.)),
    ("Used by", Some(220.)),
    ("", Some(96.)),
];

/// "Remove…" on a volume's row: the question that asks for its name, typed.
fn remove(t: &Tokens, name: &str, cx: &mut Context<ContainersView>) -> AnyElement {
    let who = name.to_owned();
    div()
        .id(gpui::SharedString::from(format!("ct-vol-{name}")))
        .flex()
        .justify_end()
        .child(
            button(t, "ct-vol-remove", "Remove…", "", false).on_click(cx.listener(
                move |v, _, _, cx| {
                    if let Some(d) = doze_desk::containers::sheets::remove_volume(&v.state, &who) {
                        cx.emit(super::ContainersEvent::Ask(Box::new(d)));
                    }
                },
            )),
        )
        .into_any_element()
}

/// The Volumes page: the same table, name, size and what uses it, and "Remove…" on each row.
pub(super) fn volumes(
    t: &Tokens,
    summary: &str,
    rows: &[VolumeLine],
    cx: &mut Context<ContainersView>,
) -> impl IntoElement {
    let widths: Vec<Option<f32>> = VOLUME_COLS.iter().map(|c| c.1).collect();
    let rows = rows
        .iter()
        .map(|r| {
            let cells = vec![
                mono(r.name.clone(), ty::SM_UP, t.bright).into_any_element(),
                figure(t, &r.size, false),
                used_by(t, &r.used_by),
                remove(t, &r.name, cx),
            ];
            parts::table_row(t, cells.into_iter().zip(widths.iter().copied()).collect())
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(parts::head(t, "Volumes", summary, Vec::new()))
        .child(parts::table(t, parts::table_head(t, &VOLUME_COLS), rows))
}
