//! The Files tab drawn: a card filling the page's height with the path bar, the folder's table (folders first, its
//! rows virtualised) and, once a file is picked, its preview beside it with Save to Downloads.

use std::ops::Range;

use doze_containers_view::Invocation;
use doze_containers_view::files::{self as words, EMPTY, VIEW_ONLY};
use doze_desk::containers::files::{DirEntry, DirListing, Listed, PREVIEW_MOST, Preview, crumbs};
use gpui::{
    AnyElement, Context, ListHorizontalSizingBehavior, SharedString, div, prelude::*, px,
    uniform_list,
};

use super::ContainersView;
use crate::instance::ui::{card, heading};
use crate::kit::{Btn, btn, mono, s};
use crate::theme::{Tokens, ty};
use crate::widgets::Mono as _;

/// A row's height, and the size and modified columns' widths.
const ROW: f32 = 30.;
const SIZE_W: f32 = 80.;
const WHEN_W: f32 = 110.;

/// The path bar: the container, then each folder down to the one shown; each but the last opens.
fn path_bar(t: &Tokens, v: &ContainersView, cx: &mut Context<ContainersView>) -> gpui::Div {
    let parts = crumbs(&v.files.at.0, &v.files.at.1);
    let last = parts.len().saturating_sub(1);
    let mut bar = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .text_size(px(ty::SM))
        .whitespace_nowrap()
        .overflow_hidden();
    for (i, c) in parts.into_iter().enumerate() {
        if i > 0 {
            bar = bar.child(div().text_color(t.dim).child("/"));
        }
        let word = div()
            .id(SharedString::from(format!("ct-files-crumb-{i}")))
            .when(i == 0, |d| d.font_weight(ty::MEDIUM))
            .child(s(&c.label));
        bar = bar.child(if i == last {
            word.text_color(t.bright)
        } else {
            let path = c.path;
            word.text_color(t.text)
                .cursor_pointer()
                .hover(|d| d.text_color(t.accent))
                .on_click(cx.listener(move |v, _, _, cx| v.files_go(&path, false, cx)))
        });
    }
    bar
}

fn columns(t: &Tokens) -> gpui::Div {
    let right =
        |w: f32, label: &'static str| div().w(px(w)).flex_none().flex().justify_end().child(label);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(14.))
        .h(px(26.))
        .px(px(10.))
        .text_size(px(ty::XS))
        .text_color(t.dim)
        .child(div().flex_1().child("Name"))
        .child(right(SIZE_W, "Size"))
        .child(right(WHEN_W, "Modified"))
}

/// One entry: its mark, name (and where a link leads), size and when it changed.
fn row(
    t: &Tokens,
    e: &DirEntry,
    (now, picked): (u64, bool),
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    let opens = e.opens();
    let mark = if opens {
        "icons/folder.svg"
    } else {
        "icons/file.svg"
    };
    let (name, cell) = (e.name.clone(), |w: f32, text: String| {
        div()
            .w(px(w))
            .flex_none()
            .flex()
            .justify_end()
            .font_features(ty::tabular())
            .text_color(t.dim)
            .child(text)
    });
    div()
        .id(SharedString::from(format!("ct-file-{}", e.name)))
        .w_full()
        .flex()
        .items_center()
        .gap(px(14.))
        .h(px(ROW))
        .px(px(10.))
        .rounded(px(6.))
        .text_size(px(ty::SM_UP))
        .cursor_pointer()
        .when(picked, |d| d.bg(t.sel))
        .hover(|d| d.bg(t.sel))
        .on_click(cx.listener(move |v, _, _, cx| v.files_open(&name, opens, cx)))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(8.))
                .whitespace_nowrap()
                .child(crate::widgets::icon(
                    mark,
                    14.,
                    if opens { t.accent } else { t.dim },
                ))
                .child(div().flex_none().text_color(t.bright).child(s(&e.name)))
                .children(words::link(e).map(|l| {
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_color(t.dim)
                        .child(l)
                })),
        )
        .child(cell(SIZE_W, words::size(e)))
        .child(cell(WHEN_W, words::modified(e, now)))
        .into_any_element()
}

impl ContainersView {
    fn file_rows(
        &mut self,
        t: &Tokens,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(Listed::Shown(l)) = self.files.listed.clone() else {
            return Vec::new();
        };
        let (now, picked) = (
            self.hub.now_ms(),
            self.files_picked_name().map(str::to_owned),
        );
        l.entries
            .get(range)
            .unwrap_or_default()
            .iter()
            .map(|e| row(t, e, (now, picked.as_deref() == Some(e.name.as_str())), cx))
            .collect()
    }

    fn preview_rows(&mut self, t: &Tokens, range: Range<usize>) -> Vec<AnyElement> {
        let lines = self.files.lines.clone();
        range
            .filter_map(|i| lines.get(i).cloned())
            .map(|l| {
                div()
                    .h(px(20.))
                    .px(px(12.))
                    .whitespace_nowrap()
                    .text_color(t.text)
                    .child(l)
                    .into_any_element()
            })
            .collect()
    }
}

/// A sentence where the table would be (reading, empty, refused), with what to do when there is something.
fn said(t: &Tokens, head: String, body: Option<String>, act: Option<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .gap(px(8.))
        .pt(px(18.))
        .px(px(10.))
        .child(div().text_size(px(ty::MD)).text_color(t.text).child(head))
        .children(body.map(|b| div().text_size(px(ty::SM)).text_color(t.dim).child(b)))
        .children(act.map(|a| div().flex().pt(px(6.)).child(a)))
        .into_any_element()
}

fn table(
    t: &Tokens,
    v: &ContainersView,
    l: &DirListing,
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    if l.entries.is_empty() {
        return said(t, EMPTY.to_owned(), None, None);
    }
    let tt = *t;
    let list = uniform_list(
        "ct-files-rows",
        l.entries.len(),
        cx.processor(move |v: &mut ContainersView, range: Range<usize>, _, cx| {
            v.file_rows(&tt, range, cx)
        }),
    )
    .track_scroll(&v.files.rows)
    .flex_1();
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(columns(t))
        .child(list)
        .children(words::more(l).map(|m| {
            div()
                .flex_none()
                .pt(px(6.))
                .px(px(10.))
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child(m)
        }))
        .into_any_element()
}

fn folder(t: &Tokens, v: &ContainersView, cx: &mut Context<ContainersView>) -> AnyElement {
    match &v.files.listed {
        // For a moment nothing is said: most folders are read by then.
        None if !v.files.slow => div().flex_1().into_any_element(),
        None => said(t, "reading…".to_owned(), None, None),
        Some(Listed::Shown(l)) => table(t, v, l, cx),
        Some(Listed::Asleep) => {
            let (head, body) = words::asleep(&v.files.at.0);
            let wake = btn(t, "ct-files-wake", "Wake", "", Btn::Primary, None)
                .on_click(cx.listener(|v, _, _, cx| v.files_wake(cx)));
            said(t, head, Some(body), Some(wake.into_any_element()))
        }
        Some(Listed::TooOld) => {
            let (head, body) = words::too_old(Invocation::DOZE);
            said(t, head, Some(body), None)
        }
        Some(Listed::Failed(why)) => said(t, why.clone(), None, None),
    }
}

/// The preview's body: the text, virtualised and never wrapped (it scrolls sideways), or why there is none.
fn preview_body(
    t: &Tokens,
    v: &ContainersView,
    shown: Option<&Preview>,
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    match shown {
        None => said(t, "reading…".to_owned(), None, None),
        Some(Preview::Text(_)) => {
            let tt = *t;
            uniform_list(
                "ct-files-text",
                v.files.lines.len(),
                cx.processor(move |v: &mut ContainersView, range: Range<usize>, _, _| {
                    v.preview_rows(&tt, range)
                }),
            )
            .track_scroll(&v.files.text)
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .with_width_from_item(v.files.widest)
            .flex_1()
            .mono_face()
            .text_size(px(ty::SM))
            .into_any_element()
        }
        Some(Preview::NoText(why)) => said(t, why.said(u64::from(PREVIEW_MOST)), None, None),
        Some(Preview::Asleep) => said(t, words::asleep(&v.files.at.0).0, None, None),
        Some(Preview::TooOld) => said(t, words::too_old(Invocation::DOZE).0, None, None),
        Some(Preview::Failed(why)) => said(t, why.clone(), None, None),
    }
}

/// The preview pane: the file's name, Save to Downloads and Close, then its text or why there is none.
fn preview(t: &Tokens, v: &ContainersView, cx: &mut Context<ContainersView>) -> Option<AnyElement> {
    let (_, shown) = v.files.picked.as_ref()?;
    let name = v.files_picked_name().unwrap_or_default().to_owned();
    let save = btn(
        t,
        "ct-files-save",
        if v.files.saving {
            "Saving…"
        } else {
            "Save to Downloads"
        },
        "",
        Btn::Plain,
        None,
    )
    .on_click(cx.listener(|v, _, _, cx| v.files_save(cx)));
    let close = btn(t, "ct-files-close", "Close", "", Btn::Quiet, None)
        .on_click(cx.listener(|v, _, _, cx| v.files_unpick(cx)));
    let head = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .pb(px(8.))
        .child(
            mono(name, ty::SM_UP, t.bright)
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap(),
        )
        .child(save)
        .child(close);
    let body = preview_body(t, v, shown.as_ref(), cx);
    Some(
        div()
            .flex()
            .flex_col()
            .w(gpui::relative(0.5))
            .flex_none()
            .min_h_0()
            .rounded(px(8.))
            .bg(t.well)
            .py(px(10.))
            .child(head)
            .child(body)
            .into_any_element(),
    )
}

/// The tab: a card filling the page's height, the path bar fixed, the table and the preview scrolling each alone.
pub(in crate::containers) fn tab(
    t: &Tokens,
    v: &ContainersView,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    card(t)
        .flex_1()
        .min_h_0()
        .child(heading(t, "Files", Some(VIEW_ONLY)).flex_none())
        .child(path_bar(t, v, cx))
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap(px(14.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .child(folder(t, v, cx)),
                )
                .children(preview(t, v, cx)),
        )
}
