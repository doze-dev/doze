//! The value viewer's rows (`value_rows`) drawn, as what they are: JSON lines that fold, text in the mono face (wrapped
//! or not), bytes as hex rows, and key–value pairs in a well.

use doze_desk::page::json::{JsonLine, Tok};
use doze_desk::page::viewer::Viewer;
use gpui::{
    AnyElement, App, Entity, HighlightStyle, IntoElement, SharedString, StyledText, div, list,
    prelude::*, px,
};

use super::ConsoleTabView;
use super::blocks::Draw;
use super::value::on;
use super::value_rows::Row;
use super::work::ValueSlot;
use crate::kit::{Btn, btn};
use crate::theme::{Tokens, alpha, ty};
use crate::widgets::Mono as _;

/// A line's height in the mono face.
pub(super) const LINE: f32 = 19.;

#[cfg(test)]
thread_local! {
    /// How many rows were drawn, for the tests.
    pub(crate) static DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What every row of a viewer is drawn with.
struct With {
    t: Tokens,
    id: String,
    live: Option<Entity<ConsoleTabView>>,
    key_w: f32,
    nowrap: bool,
    loading: bool,
}

impl Draw<'_> {
    /// The value: a list of its rows, filling the viewer.
    pub(super) fn rows(&self, id: &str, s: &ValueSlot) -> AnyElement {
        let Some(rows) = &s.rows else {
            return div().into_any_element();
        };
        let with = With {
            t: *self.t,
            id: id.to_owned(),
            live: self.live.clone(),
            key_w: rows.key_w,
            nowrap: s.nowrap,
            loading: s.viewer.loading,
        };
        let all = rows.all.clone();
        let draw = move |i: usize, _: &mut gpui::Window, _: &mut App| match all.get(i) {
            Some((above, row)) => div().pt(px(*above)).child(with.row(row)).into_any_element(),
            None => div().into_any_element(),
        };
        let out = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .mono_face()
            .text_size(px(ty::SM))
            .line_height(px(LINE))
            .child(list(rows.list.clone(), draw).flex_1().min_h_0());
        crate::motion::settle("value-doc", out, 160)
    }
}

impl With {
    fn row(&self, row: &Row) -> AnyElement {
        #[cfg(test)]
        DRAWN.with(|n| n.set(n.get() + 1));
        let t = &self.t;
        match row {
            Row::Pair(k, v, ends) => self.pair(k, v, *ends),
            Row::Note(n) => words(t, ty::XS, n.clone()),
            Row::Json(i, l, folded) => self.json(*i, l, *folded),
            Row::Text(l) => div()
                .min_h(px(LINE))
                .text_color(t.bright)
                .when(self.nowrap, |d| {
                    d.whitespace_nowrap().overflow_hidden().text_ellipsis()
                })
                .child(l.clone())
                .into_any_element(),
            Row::Bytes(r) => bytes(t, r),
            Row::More(n) => {
                let said =
                    format!("{n} more lines: fold what you have read, or Copy to take all of it.");
                div()
                    .pt(px(6.))
                    .child(words(t, ty::SM, said.into()))
                    .into_any_element()
            }
            Row::Empty => div()
                .py(px(6.))
                .child(words(t, ty::SM, "Empty.".into()))
                .into_any_element(),
            Row::Rest(said) => self.rest(said),
        }
    }

    /// One line of the JSON; a container's has a chevron that folds it.
    fn json(&self, i: usize, l: &JsonLine, folded: Option<bool>) -> AnyElement {
        let t = &self.t;
        let chevron = l.opens().then(|| {
            let name = format!("fold-{}-{i}", self.id);
            let mut c = div()
                .id(SharedString::from(name.clone()))
                .absolute()
                .left(px(-16. + 16. * l.depth as f32))
                .top(px(0.))
                .size(px(LINE))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .child(chevron(t, &name, folded.is_none()));
            let key = self.id.clone();
            if let Some(click) = on(&self.live, move |v, cx| {
                if let Some(s) = v.work.values.get_mut(&key)
                    && !s.folded.remove(&i)
                {
                    s.folded.insert(i);
                }
                cx.notify();
            }) {
                c = c.cursor_pointer().hover(|s| s.bg(t.sel)).on_click(click);
            }
            c
        });
        let line = div()
            .relative()
            .pl(px(4. + 16. * l.depth as f32))
            .min_h(px(LINE))
            .children(chevron)
            .child(json_line(t, l, folded));
        div().pl(px(14.)).child(line).into_any_element()
    }

    /// A pair (a header, a hash's field) in the well they share: the name in a column, the value beside it, wrapping.
    fn pair(&self, k: &SharedString, v: &SharedString, (first, last): (bool, bool)) -> AnyElement {
        let t = &self.t;
        div()
            .flex()
            .items_start()
            .gap(px(12.))
            .px(px(12.))
            .py(px(4.))
            .bg(t.well)
            .border_color(t.line)
            .border_x_1()
            .border_t_1()
            .when(first, |d| d.rounded_t(px(8.)))
            .when(last, |d| d.rounded_b(px(8.)).border_b_1())
            .child(
                div()
                    .w(px(self.key_w))
                    .flex_none()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_color(t.dim)
                    .child(k.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(t.bright)
                    .child(v.clone()),
            )
            .into_any_element()
    }

    /// How much of the value is here, and "Load the rest".
    fn rest(&self, said: &SharedString) -> AnyElement {
        let (t, id) = (&self.t, &self.id);
        let key = id.clone();
        let row = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .pt(px(2.))
            .font_family(crate::widgets::UI_FAMILY)
            .child(words(t, ty::SM, said.clone()));
        if self.loading {
            let name = SharedString::from(format!("value-more-{id}"));
            row.child(crate::widgets::spinner(name, 12., t.dim))
                .into_any_element()
        } else {
            let click = on(&self.live, move |v, cx| v.value_ask(&key, Viewer::rest, cx));
            row.children(click.map(|click| {
                let name = SharedString::from(format!("value-rest-{id}"));
                btn(t, name, "Load the rest", "", Btn::Plain, Some(click))
            }))
            .into_any_element()
        }
    }
}

/// Words of the viewer's own among the value's rows.
fn words(t: &Tokens, size: f32, said: SharedString) -> AnyElement {
    div()
        .font_family(crate::widgets::UI_FAMILY)
        .text_size(px(size))
        .text_color(t.dim)
        .child(said)
        .into_any_element()
}

/// Sixteen bytes: the offset dim, the bytes as they are, their text bright.
fn bytes(t: &Tokens, r: &str) -> AnyElement {
    let (off, rest) = r.split_at(8.min(r.len()));
    let (bytes, ascii) = rest.split_at(51.min(rest.len()));
    let part = |s: &str, color| {
        div()
            .text_color(color)
            .child(SharedString::from(s.to_owned()))
    };
    div()
        .flex()
        .whitespace_nowrap()
        .child(part(off, t.dim))
        .child(part(bytes, t.text))
        .child(part(ascii, t.bright))
        .into_any_element()
}

/// The chevron the console's folds share with the Containers list's groups.
pub(super) use crate::widgets::chevron;

/// One JSON line in colour (`folded` when it is, with whether a comma follows what closes it): the key bright, strings, figures and words each their own hue, the marks dim.
fn json_line(t: &Tokens, l: &JsonLine, folded: Option<bool>) -> StyledText {
    let mut s = String::new();
    let mut runs: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    let mut put = |s: &mut String, piece: &str, color: gpui::Hsla| {
        let at = s.len();
        s.push_str(piece);
        runs.push((
            at..s.len(),
            HighlightStyle {
                color: Some(color),
                ..HighlightStyle::default()
            },
        ));
    };
    if let Some(k) = &l.key {
        put(&mut s, k, t.bright);
        put(&mut s, ": ", t.dim);
    }
    match &l.tok {
        Tok::Open(c) if folded.is_some() => {
            put(&mut s, &format!("{c} "), t.dim);
            put(&mut s, &l.folded(), alpha(t.dim, 0.9));
            put(
                &mut s,
                &format!(" {}", if *c == '{' { '}' } else { ']' }),
                t.dim,
            );
        }
        Tok::Open(c) | Tok::Close(c) => put(&mut s, &c.to_string(), t.dim),
        Tok::Empty(e) => put(&mut s, e, t.dim),
        Tok::Str(v) => put(&mut s, v, t.cat(0)),
        Tok::Num(v) => put(&mut s, v, t.cat(1)),
        Tok::Lit(v) => put(&mut s, v, t.cat(2)),
    }
    if l.comma || folded == Some(true) {
        put(&mut s, ",", t.dim);
    }
    StyledText::new(s).with_highlights(runs)
}
