//! The Setup tab drawn: its bar (the files, Copy, Reveal in Finder, Edit in your editor), the loader's mistake, and the
//! lines in a virtual list of fixed rows that scrolls both ways (code never wraps), only the rows in view built.

use std::ops::Range;

use doze_desk::setup::{Header, Ink, Line};
use gpui::{
    AnyElement, Context, FontWeight, HighlightStyle, Hsla, IntoElement,
    ListHorizontalSizingBehavior, MouseButton, MouseDownEvent, StyledText, div, prelude::*, px,
    uniform_list,
};

use super::super::OverviewView;
use super::Row;
use crate::actions::EditConfig;
use crate::kit::{Btn, btn, chip_of, s};
use crate::outward::Probe as _;
use crate::theme::{Tokens, mix, ty};
use crate::widgets::Mono as _;

/// A row's height: one line of code.
pub(crate) const ROW: f32 = 20.;

/// The tab: its bar, the mistake (if the files do not load), the lines.
pub(in crate::overview) fn view(
    t: &Tokens,
    v: &mut OverviewView,
    cx: &mut Context<OverviewView>,
) -> AnyElement {
    v.go_to_mistake();
    let body = match v.setup.read.as_ref().map(|r| r.files.len()) {
        Some(n) if n > 0 => lines(t, v, cx),
        _ => none(t, &v.setup.dir),
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .mx(px(28.))
        .mb(px(14.))
        .gap(px(10.))
        .child(bar(t, v, cx))
        .children(mistake(t, v, cx))
        .child(body)
        .into_any_element()
}

/// No config file in the folder (or the folder is not there).
fn none(t: &Tokens, dir: &str) -> AnyElement {
    div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .text_color(t.dim)
        .child(s(&format!("No doze.hcl in {dir}.")))
        .into_any_element()
}

/// The bar: what is shown, and what can be done with it.
fn bar(t: &Tokens, v: &OverviewView, cx: &mut Context<OverviewView>) -> impl IntoElement {
    let files = v
        .setup
        .read
        .as_ref()
        .map(|r| r.files.as_slice())
        .unwrap_or_default();
    let lines: usize = files.iter().map(|f| f.lines.len()).sum();
    let what = match files {
        [] => String::new(),
        [one] => format!("{} · {lines} lines · read-only", one.name),
        more => format!("{} files · {lines} lines · read-only", more.len()),
    };
    let picked = v.setup.picked.map(|(a, b)| a.abs_diff(b) + 1);
    let has = !files.is_empty();
    let copy = btn(
        t,
        "setup-copy",
        "Copy",
        "",
        Btn::Plain,
        Some(Box::new(
            cx.listener(|v, _, _, cx| v.copy_setup_file(0, cx)),
        )),
    );
    let reveal = btn(
        t,
        "setup-reveal",
        concat!("Reveal in ", doze_desk::file_manager!()),
        "",
        Btn::Plain,
        Some(Box::new(cx.listener(|v, _, _, cx| v.reveal_setup(0, cx)))),
    );
    let edit = btn(
        t,
        "setup-edit",
        "Edit in your editor",
        &chip_of("Edit doze.hcl"),
        Btn::Plain,
        Some(Box::new(|_, window, cx| {
            window.dispatch_action(Box::new(EditConfig), cx)
        })),
    );
    let copy = copy.debug_selector(|| "setup-copy".into());
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child(s(&what))
                .probe("setup-what", what.clone()),
        )
        .children(picked.map(|n| {
            let words = format!("{n} picked · {} copies them", chip_of_copy());
            div()
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .whitespace_nowrap()
                .child(s(&words))
        }))
        .when(has, |d| d.child(copy).child(reveal))
        .child(edit)
}

/// The key that copies picked lines, as a chip writes it.
fn chip_of_copy() -> String {
    crate::actions::key_words("cmd-c")
}

/// The loader's words, over the file: where, what, what to write. A click scrolls to the line.
fn mistake(t: &Tokens, v: &OverviewView, cx: &mut Context<OverviewView>) -> Option<AnyElement> {
    let ce = v.setup_error()?;
    let problem = ce.problem();
    let row = v.mistake_row();
    let card = div()
        .id("setup-mistake")
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(3.))
        .px(px(14.))
        .py(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(mix(t.bad, t.panel, 50.))
        .bg(mix(t.bad, t.panel, 10.))
        .child(
            div()
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .child(s(&problem)),
        )
        .when(!ce.detail.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(ty::SM))
                    .text_color(t.text)
                    .child(s(&ce.detail)),
            )
        })
        .when(!ce.hint.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(ty::SM))
                    .text_color(t.dim)
                    .child(s(&format!("To fix it: {}", ce.hint))),
            )
        })
        .probe("setup-mistake", problem.clone())
        .debug_selector(|| "setup-mistake".into());
    Some(match row {
        Some(r) => card
            .cursor_pointer()
            .on_click(cx.listener(move |v, _, _, cx| {
                v.setup
                    .scroll
                    .scroll_to_item(r, gpui::ScrollStrategy::Center);
                cx.notify();
            }))
            .into_any_element(),
        None => card.into_any_element(),
    })
}

/// The lines, every file's, in one virtual list.
fn lines(t: &Tokens, v: &OverviewView, cx: &mut Context<OverviewView>) -> AnyElement {
    let rows = v.setup.rows.clone();
    let widest = widest_row(v, &rows);
    let t = *t;
    let list = uniform_list(
        "setup-lines",
        rows.len(),
        cx.processor(move |v: &mut OverviewView, range: Range<usize>, _, cx| {
            v.setup_rows(&t, range, cx)
        }),
    )
    .track_scroll(&v.setup.scroll)
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .with_width_from_item(widest)
    .flex_1()
    .py(px(8.));
    div()
        .id("setup-code")
        .debug_selector(|| "setup-code".into())
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .rounded(px(10.))
        .border_1()
        .border_color(t.line)
        .bg(t.well)
        .mono_face()
        .text_size(px(ty::SM))
        .line_height(px(ROW))
        .child(list)
        .into_any_element()
}

/// The row of the longest line, which the list is as wide as.
fn widest_row(v: &OverviewView, rows: &[Row]) -> Option<usize> {
    let files = &v.setup.read.as_ref()?.files;
    let (f, file) = files.iter().enumerate().max_by_key(|(_, f)| {
        f.lines
            .get(f.widest())
            .map_or(0, |l| l.text.chars().count())
    })?;
    let l = file.widest();
    rows.iter().position(|r| *r == Row::Code(f, l))
}

impl OverviewView {
    /// The rows `range`, built now.
    fn setup_rows(
        &mut self,
        t: &Tokens,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rows = self.setup.rows.clone();
        let digits = self
            .setup
            .read
            .as_ref()
            .and_then(|r| r.files.iter().map(|f| f.lines.len()).max())
            .map_or(1, |n| n.to_string().len());
        let gutter = 24. + 8. * digits.max(2) as f32;
        let bad = self.mistake_row();
        let picked = self.setup.picked.map(|(a, b)| (a.min(b), a.max(b)));
        range
            .filter_map(|i| {
                let row = *rows.get(i)?;
                Some(match row {
                    Row::Gap => div().h(px(ROW)).into_any_element(),
                    Row::Head(f) => self.head_row(t, f, gutter, cx),
                    Row::Code(f, l) => {
                        let on = picked.is_some_and(|(a, b)| i >= a && i <= b);
                        self.code_row(t, (i, f, l), gutter, (bad == Some(i), on), cx)
                    }
                })
            })
            .collect()
    }

    /// A file's name, a small heading; with more than one file, its own Copy.
    fn head_row(&self, t: &Tokens, f: usize, gutter: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(file) = self.setup_file(f) else {
            return div().h(px(ROW)).into_any_element();
        };
        let several = self.setup.read.as_ref().is_some_and(|r| r.files.len() > 1);
        let mut name = file.name.clone();
        if file.cut {
            name.push_str(" · cut at 4 MB");
        }
        if let Some(why) = &file.unread {
            name.push_str(&format!(" · could not be read: {why}"));
        }
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(ROW))
            .pl(px(gutter))
            .font_family(crate::widgets::UI_FAMILY)
            .text_size(px(ty::XS))
            .font_weight(ty::SEMIBOLD)
            .text_color(t.dim)
            .whitespace_nowrap()
            .child(s(&name))
            .when(several, |d| {
                d.child(
                    div()
                        .id(("setup-copy-file", f))
                        .cursor_pointer()
                        .font_weight(ty::MEDIUM)
                        .hover(|d| d.text_color(t.bright))
                        .child("Copy")
                        .on_click(cx.listener(move |v, _, _, cx| v.copy_setup_file(f, cx))),
                )
            })
            .into_any_element()
    }

    /// One line: its number in the gutter (the mistake's in red), its text in colour; a click picks it.
    fn code_row(
        &self,
        t: &Tokens,
        (row, f, l): (usize, usize, usize),
        gutter: f32,
        (bad, on): (bool, bool),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(file) = self.setup_file(f) else {
            return div().h(px(ROW)).into_any_element();
        };
        let line = file.lines.get(l).cloned().unwrap_or_default();
        let head = file.headers.iter().find(|h| h.line == l).cloned();
        let number = div()
            .w(px(gutter))
            .flex_none()
            .pr(px(12.))
            .flex()
            .justify_end()
            .text_color(if bad { t.bad } else { t.dim })
            .when(bad, |d| d.font_weight(ty::SEMIBOLD))
            .child(s(&(l + 1).to_string()));
        div()
            .id(("setup-line", row))
            .flex()
            .h(px(ROW))
            .min_w_full()
            .pr(px(16.))
            .whitespace_nowrap()
            .when(bad, |d| d.bg(mix(t.bad, t.well, 16.)))
            .when(on && !bad, |d| d.bg(t.pick))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                    v.pick_setup(row, e.modifiers.shift, cx)
                }),
            )
            .child(number)
            .child(self.code(t, &line, head.as_ref(), row, cx))
            .probe(format!("setup-line-{row}"), line.text.clone())
            .into_any_element()
    }

    /// A line's text; a block's name that is an instance of the stack is a link to its page.
    fn code(
        &self,
        t: &Tokens,
        line: &Line,
        head: Option<&Header>,
        row: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(h) = head.filter(|h| self.has_instance(&h.name)) else {
            return painted(t, line, 0..line.text.len()).into_any_element();
        };
        let name = h.name.clone();
        let link = div()
            .id(("setup-open", row))
            .flex_none()
            .cursor_pointer()
            .text_color(t.accent)
            .hover(|d| d.underline())
            .child(s(line.text.get(h.at.clone()).unwrap_or_default()))
            .probe(format!("setup-open-{name}"), name.clone())
            .debug_selector(|| format!("setup-open-{}", h.name))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |v, _, _, cx| v.open(&name, None, cx)));
        div()
            .flex()
            .child(painted(t, line, 0..h.at.start))
            .child(link)
            .child(painted(t, line, h.at.end..line.text.len()))
            .into_any_element()
    }
}

/// The bytes `part` of a line, in its colours.
fn painted(t: &Tokens, line: &Line, part: Range<usize>) -> impl IntoElement {
    let text = line.text.get(part.clone()).unwrap_or_default().to_owned();
    let runs: Vec<(Range<usize>, HighlightStyle)> = line
        .spans
        .iter()
        .filter_map(|(r, ink)| {
            let (a, b) = (r.start.max(part.start), r.end.min(part.end));
            (b > a).then(|| ((a - part.start)..(b - part.start), style(t, *ink)))
        })
        .collect();
    div()
        .flex_none()
        .text_color(t.text)
        .child(StyledText::new(text).with_highlights(runs))
}

/// An ink's colour and weight, from the theme: the categorical ramp for values, the text's greys for structure.
fn style(t: &Tokens, ink: Ink) -> HighlightStyle {
    let (color, weight): (Hsla, Option<FontWeight>) = match ink {
        Ink::Plain => (t.text, None),
        Ink::Punct | Ink::Comment => (t.dim, None),
        Ink::Block => (t.bright, Some(ty::SEMIBOLD)),
        Ink::Label => (t.bright, None),
        Ink::Key => (t.cat(0), None),
        Ink::Str => (t.cat(1), None),
        Ink::Num | Ink::Lit => (t.cat(2), None),
        Ink::Interp => (t.cool, None),
        Ink::Heredoc => (t.cat(1), Some(ty::SEMIBOLD)),
    };
    HighlightStyle {
        color: Some(color),
        font_weight: weight,
        ..HighlightStyle::default()
    }
}

/// The keys bar on the Setup tab.
pub(in crate::overview) fn keys() -> (Vec<(String, &'static str)>, &'static str) {
    (
        vec![
            (chip_of("Edit doze.hcl"), "edit in your editor"),
            (chip_of("Close"), "home"),
        ],
        "read-only · click a line to pick it, shift-click for more, ⌘C copies them",
    )
}
