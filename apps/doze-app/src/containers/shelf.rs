//! Storyboard app-08: the images (what each holds alone and shares, when it was pulled, what uses it; one built for
//! another architecture "runs translated"), the clean-up a dry run priced before the button, and the volumes.

use doze_containers_view::shelf::VolumeLine;
use doze_desk::containers::ImagesPage;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::parts::Col;
use super::{ContainersView, parts};
use crate::instance::ui::{button, card};
use crate::kit::{mono, s};
use crate::theme::{Tokens, ty};

const fn col(name: &'static str, w: Option<f32>, min: f32, narrow: bool) -> Col {
    Col {
        name,
        w,
        min,
        narrow,
    }
}

/// In a narrow window Shared and Pulled leave; what an image holds alone and what uses it stay.
const IMAGE_COLS: [Col; 6] = [
    col("Image", None, 140., true),
    col("Built for", Some(170.), 70., true),
    col("Own", Some(80.), 56., true),
    col("Shared", Some(80.), 56., false),
    col("Pulled", Some(110.), 80., false),
    col("Used by", Some(160.), 60., true),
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

/// An image's or a volume's name: on one line, cut when its column gives way.
fn name(t: &Tokens, name: &str) -> AnyElement {
    mono(name.to_owned(), ty::SM_UP, t.bright)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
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
    wide: bool,
    cx: &mut Context<ContainersView>,
) -> impl IntoElement {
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
                name(t, &r.name),
                built,
                figure(t, &r.own, false),
                figure(t, &r.shared, true),
                text(t, &r.pulled, true),
                used_by(t, &r.used_by),
            ];
            parts::table_row(t, &IMAGE_COLS, wide, cells)
        })
        .collect();
    let mut out = div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(parts::head(t, "Images", &p.summary, Vec::new()))
        .child(parts::table(
            t,
            parts::table_head(t, &IMAGE_COLS, wide),
            rows,
        ));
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

const VOLUME_COLS: [Col; 4] = [
    col("Volume", None, 120., true),
    col("Size", Some(100.), 60., true),
    col("Used by", Some(220.), 60., true),
    col("", Some(96.), 96., true),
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
    wide: bool,
    cx: &mut Context<ContainersView>,
) -> impl IntoElement {
    let rows = rows
        .iter()
        .map(|r| {
            let cells = vec![
                name(t, &r.name),
                figure(t, &r.size, false),
                used_by(t, &r.used_by),
                remove(t, &r.name, cx),
            ];
            parts::table_row(t, &VOLUME_COLS, wide, cells)
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(parts::head(t, "Volumes", summary, Vec::new()))
        .child(parts::table(
            t,
            parts::table_head(t, &VOLUME_COLS, wide),
            rows,
        ))
}
