//! A long value in a console's viewer (`crate::console`, its `value_rows`): every line is there and a frame draws those
//! in view; folding and loading more keep the place.
#![allow(clippy::unwrap_used)]

use doze_desk::page::value::ValueDoc;
use doze_desk::page::viewer::{Ask, Viewer, Want};
use gpui::{Entity, ListOffset, TestAppContext, VisualTestContext, px};
use serde_json::{Value, json};

use super::tests::{settle, window};
use crate::console::ConsoleTabView;
use crate::console::value_body::DRAWN;
use crate::console::value_rows::Row;

/// The viewer's block on that tab.
const SLOT: &str = "value";

fn console(
    cx: &mut TestAppContext,
) -> (
    crate::source::Source,
    Entity<ConsoleTabView>,
    &mut VisualTestContext,
) {
    let (src, root, vcx) = window(cx, "consoles");
    settle(&src, &root, vcx);
    vcx.update(|window, cx| root.update(cx, |r, cx| r.open_instance("cache", window, cx)));
    vcx.run_until_parked();
    let page = vcx.update(|_, cx| root.read(cx).inside_instance().unwrap());
    vcx.update(|window, cx| page.update(cx, |p, cx| p.set_tab("console:keys", window, cx)));
    vcx.run_until_parked();
    let c = vcx.update(|_, cx| page.read(cx).console_tab().unwrap());
    (src, c, vcx)
}

/// Has the viewer show `v`, as an answer does.
fn show(c: &Entity<ConsoleTabView>, v: Value, vcx: &mut VisualTestContext) {
    let v: doze_control::ValueView = serde_json::from_value(v).unwrap();
    vcx.update(|_, cx| {
        c.update(cx, |c, cx| {
            let s = c.work.values.get_mut(SLOT).unwrap();
            s.viewer.want = Some(Want {
                ident: "x".into(),
                ..Want::default()
            });
            s.viewer.doc = Some(ValueDoc::first(&v));
            s.viewer.reads += 1;
            cx.notify();
        });
    });
    vcx.run_until_parked();
}

/// The rows there are, the rows one more frame draws, and the row at the top.
fn rows(c: &Entity<ConsoleTabView>, vcx: &mut VisualTestContext) -> (usize, usize, usize) {
    DRAWN.with(|n| n.set(0));
    vcx.update(|_, cx| c.update(cx, |_, cx| cx.notify()));
    vcx.run_until_parked();
    let drawn = DRAWN.with(std::cell::Cell::get);
    vcx.update(|_, cx| {
        let s = c.read(cx).work.values.get(SLOT).unwrap();
        let r = s.rows.as_ref().unwrap();
        (r.all.len(), drawn, r.list.logical_scroll_top().item_ix)
    })
}

fn to(c: &Entity<ConsoleTabView>, item_ix: usize, vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| {
        let s = c.read(cx).work.values.get(SLOT).unwrap();
        s.rows.as_ref().unwrap().list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(0.),
        });
    });
}

#[gpui::test]
fn a_frame_draws_the_lines_in_view_of_a_long_value(cx: &mut TestAppContext) {
    let (_src, c, vcx) = console(cx);
    let text: Vec<String> = (0..2_500).map(|i| format!("line {i}")).collect();
    let text = text.join("\n");
    show(
        &c,
        json!({"media": "text", "body": text, "size": text.len()}),
        vcx,
    );
    // 2,000 lines, and how many more there are.
    let (all, drawn, _) = rows(&c, vcx);
    assert_eq!(all, 2_001);
    assert!((10..200).contains(&drawn), "{drawn} rows drawn");
    let bytes = "0123456789abcdef".repeat(1_500);
    show(
        &c,
        json!({"media": "bytes", "body": bytes, "size": bytes.len()}),
        vcx,
    );
    let (all, drawn, _) = rows(&c, vcx);
    assert_eq!(all, 1_500);
    assert!((10..200).contains(&drawn), "{drawn} rows drawn");
}

#[gpui::test]
fn folding_and_loading_more_keep_the_place(cx: &mut TestAppContext) {
    let (_src, c, vcx) = console(cx);
    // `[`, three lines each, `]`.
    let body = serde_json::to_string(&(0..500).map(|i| json!({"id": i})).collect::<Vec<_>>());
    let body = body.unwrap();
    show(
        &c,
        json!({"media": "json", "body": body, "size": body.len()}),
        vcx,
    );
    assert_eq!(rows(&c, vcx).0, 1_502);
    to(&c, 301, vcx);
    vcx.update(|_, cx| {
        c.update(cx, |c, cx| {
            let s = c.work.values.get_mut(SLOT).unwrap();
            s.folded.insert(304);
            cx.notify();
        });
    });
    vcx.run_until_parked();
    let (all, _, top) = rows(&c, vcx);
    assert_eq!((all, top), (1_500, 301));
    let folded = vcx.update(|_, cx| {
        let s = c.read(cx).work.values.get(SLOT).unwrap();
        let rows = s.rows.as_ref().unwrap();
        matches!(rows.all.get(304), Some((_, Row::Json(304, _, Some(true)))))
    });
    assert!(folded, "the line folded, and the comma after it");
    // The same value, a part more of it.
    let text = "a line\n".repeat(900);
    let part = json!({"media": "text", "body": text, "size": 2 * text.len(), "more": true,
        "pairs": [{"key": "k", "value": "v"}, {"key": "l", "value": "w"}]});
    show(&c, part, vcx);
    // Two pairs, the lines, and the rest to load.
    assert_eq!(rows(&c, vcx).0, 2 + 901 + 1);
    to(&c, 700, vcx);
    let text = text.repeat(2);
    show(
        &c,
        json!({"media": "text", "body": text, "size": text.len()}),
        vcx,
    );
    let (all, _, top) = rows(&c, vcx);
    assert_eq!((all, top), (1_801, 700));
}

/// Asks as `f` says and hands the answer `v` over, all before the window draws again.
fn asked_and_answered(
    c: &Entity<ConsoleTabView>,
    f: impl FnOnce(&mut Viewer) -> Option<Ask>,
    v: Value,
    vcx: &mut VisualTestContext,
) {
    let v: doze_control::ValueView = serde_json::from_value(v).unwrap();
    vcx.update(|_, cx| {
        c.update(cx, |c, cx| {
            let s = c.work.values.get_mut(SLOT).unwrap();
            let ask = f(&mut s.viewer).unwrap();
            assert_eq!(ask.offset, v.offset);
            s.viewer.answered(&ask, Ok(v));
            cx.notify();
        });
    });
    vcx.run_until_parked();
}

/// The rest of a value may come before the next frame: nothing drawn has said that it was loading.
#[gpui::test]
fn the_rest_shows_when_it_comes_before_the_next_frame(cx: &mut TestAppContext) {
    let (_src, c, vcx) = console(cx);
    let part = "a line\n".repeat(100);
    let size = 2 * part.len();
    let want = Want {
        ident: "x".into(),
        ..Want::default()
    };
    let first = json!({"media": "text", "body": part, "size": size, "more": true});
    asked_and_answered(&c, |v| v.follow(Some(want), false), first, vcx);
    // The lines, and the rest to load.
    assert_eq!(rows(&c, vcx).0, 101 + 1);
    let rest = json!({"media": "text", "body": part, "size": size, "offset": part.len()});
    asked_and_answered(&c, Viewer::rest, rest, vcx);
    assert_eq!(rows(&c, vcx).0, 201);
}
