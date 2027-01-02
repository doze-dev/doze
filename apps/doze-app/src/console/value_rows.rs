//! What the value viewer shows as the rows of one list: the pairs, a note on the JSON, the body's lines and what there
//! is to load. They are made when the value or how it is shown changed, and a frame draws those in view. At most
//! [`MOST`] lines are laid out; past it the viewer says how many more there are, and Copy has them all.

use std::collections::HashSet;
use std::rc::Rc;

use doze_desk::page::json::{JsonLine, visible};
use doze_desk::page::value::{Shown, ValueDoc, hex};
use gpui::{ListAlignment, ListState, SharedString, px};

use super::work::{ValueSlot, Work};

/// The most pairs, and the most lines (or hex rows), laid out.
const MOST: usize = 2000;
/// The room between the viewer's parts.
const GAP: f32 = 10.;

/// One row.
pub(crate) enum Row {
    /// A pair, and whether it is the first and the last of them.
    Pair(SharedString, SharedString, (bool, bool)),
    Note(SharedString),
    /// The JSON's line of this number; folded, and then whether a comma follows what closes it.
    Json(usize, JsonLine, Option<bool>),
    Text(SharedString),
    Bytes(SharedString),
    /// So many lines are not laid out.
    More(usize),
    Empty,
    /// The next part of the value is there to load.
    Rest(SharedString),
}

/// The rows, each with the room above it, and the list that draws them.
pub(crate) struct Rows {
    pub(crate) all: Rc<[(f32, Row)]>,
    pub(crate) list: ListState,
    /// The width the pairs' names take.
    pub(super) key_w: f32,
    of: Of,
}

/// What the rows were made of.
#[derive(PartialEq)]
struct Of {
    ident: String,
    /// How many parts the viewer had taken.
    reads: u64,
    folded: HashSet<usize>,
    nowrap: bool,
    loading: bool,
}

fn json(lines: &[JsonLine], folded: &HashSet<usize>, rows: &mut Vec<Row>) {
    let shown = visible(lines, folded);
    let more = shown.len().saturating_sub(MOST);
    rows.extend(shown.into_iter().take(MOST).filter_map(|(i, folded)| {
        let l = lines.get(i)?;
        let close = folded.then(|| lines.get(l.end).is_some_and(|c| c.comma));
        Some(Row::Json(i, l.clone(), close))
    }));
    rows.extend((more > 0).then_some(Row::More(more)));
}

fn text(d: &ValueDoc, rows: &mut Vec<Row>) {
    let lines = d.text_str().split('\n').take(MOST);
    rows.extend(lines.map(|l| Row::Text(l.to_owned().into())));
    let more = d.lines.saturating_sub(MOST);
    rows.extend((more > 0).then_some(Row::More(more)));
}

fn bytes(d: &ValueDoc, rows: &mut Vec<Row>) {
    // Sixteen bytes a row.
    let shown = d.body.get(..MOST * 16).unwrap_or(&d.body);
    rows.extend(hex(shown).into_iter().map(|r| Row::Bytes(r.into())));
    let more = d.body.len().div_ceil(16).saturating_sub(MOST);
    rows.extend((more > 0).then_some(Row::More(more)));
}

/// Every row of `d`, with the room above it.
fn rows(d: &ValueDoc, folded: &HashSet<usize>) -> Vec<(f32, Row)> {
    let mut parts: Vec<Vec<Row>> = Vec::new();
    let last = d.pairs.len().min(MOST).saturating_sub(1);
    let pair = |(i, (k, v)): (usize, &(String, String))| {
        Row::Pair(k.clone().into(), v.clone().into(), (i == 0, i == last))
    };
    parts.push(d.pairs.iter().take(MOST).enumerate().map(pair).collect());
    if d.body.is_empty() {
        parts.extend(d.pairs.is_empty().then(|| vec![Row::Empty]));
    } else {
        parts.extend(d.json_note().map(|n| vec![Row::Note(n.into())]));
        let mut body = Vec::new();
        match (d.shown(), &d.json) {
            (Shown::Json, Some(lines)) => json(lines, folded, &mut body),
            (Shown::Bytes, _) => bytes(d, &mut body),
            _ => text(d, &mut body),
        }
        parts.push(body);
    }
    if d.more {
        parts.push(vec![Row::Rest(format!("Showing {}.", d.summary()).into())]);
    }
    let mut all = Vec::new();
    for part in parts {
        for (i, row) in part.into_iter().enumerate() {
            let above = if i == 0 && !all.is_empty() { GAP } else { 0. };
            all.push((above, row));
        }
    }
    all
}

impl Rows {
    /// The rows of `slot`, as `was` they were: made again when they changed. The same value keeps its place.
    fn of(slot: &ValueSlot, was: Option<Rows>) -> Option<Rows> {
        let d = slot.viewer.doc.as_ref()?;
        let want = slot.viewer.want.as_ref();
        let of = Of {
            ident: want.map(|w| w.ident.clone()).unwrap_or_default(),
            reads: slot.viewer.reads,
            folded: slot.folded.clone(),
            nowrap: slot.nowrap,
            loading: slot.viewer.loading,
        };
        if was.as_ref().is_some_and(|w| w.of == of) {
            return was;
        }
        let all: Rc<[_]> = rows(d, &slot.folded).into();
        let widest = d.pairs.iter().map(|(k, _)| k.chars().count()).max();
        let list = ListState::new(all.len(), ListAlignment::Top, px(200.));
        if let Some(w) = was.filter(|w| w.of.ident == of.ident) {
            list.scroll_to(w.list.logical_scroll_top());
        }
        Some(Rows {
            all,
            list,
            key_w: (widest.unwrap_or(0) as f32 * 7.4 + 4.).clamp(48., 200.),
            of,
        })
    }
}

impl Work {
    /// Every viewer's rows, before they are drawn.
    pub(super) fn lay(&mut self) {
        for slot in self.values.values_mut() {
            let was = slot.rows.take();
            slot.rows = Rows::of(slot, was);
        }
    }
}
