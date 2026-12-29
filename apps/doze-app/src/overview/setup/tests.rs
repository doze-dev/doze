//! The Setup tab in a gpui test window over the market fixture (a throwaway home): it shows doze.hcl as written, Copy
//! puts the file on the clipboard, a file saved again is read again, the loader's mistake marks its line, and a
//! block's name opens that instance's page.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};

use super::Row;
use crate::overview::View;
use crate::shell::{Root, Screen};
use crate::source::Source;

fn boot(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        let _ = crate::theme::apply(
            cx,
            crate::theme::Choice::default(),
            gpui::WindowAppearance::Light,
        );
        let keys = crate::actions::keymap(cx);
        cx.bind_keys(keys);
    });
}

/// market's page on its Setup tab, drawn at 1280 × 800; and the folder its doze.hcl is in.
fn setup(cx: &mut TestAppContext) -> (Source, Entity<Root>, &mut VisualTestContext, PathBuf) {
    boot(cx);
    let src = Source::fixture("market", None, None).unwrap();
    src.hub.set_visible(true);
    let key = src.first.clone().unwrap();
    let start = Instant::now();
    // Live, and its status in: the folder it runs from (a slow machine sees the link before the status).
    while !src
        .hub
        .stack(&key)
        .is_some_and(|s| s.link.is_live() && Path::new(&s.dir).join("doze.hcl").is_file())
    {
        assert!(start.elapsed() < Duration::from_secs(10), "no stack");
        std::thread::sleep(Duration::from_millis(20));
    }
    let dir = PathBuf::from(src.hub.stack(&key).unwrap().dir);
    let (hub, first, facts) = (src.hub.clone(), src.first.clone(), src.facts.clone());
    let (root, vcx) = cx.add_window_view(|window, cx| Root::new(hub, first, facts, window, cx));
    vcx.simulate_resize(size(px(1280.), px(800.)));
    vcx.update(|window, cx| {
        root.update(cx, |r, cx| {
            r.refresh(cx);
            r.go(Screen::Stack(key), window, cx);
        });
    });
    vcx.simulate_keystrokes("5");
    draw(vcx);
    (src, root, vcx, dir)
}

fn draw(vcx: &mut VisualTestContext) {
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
}

fn centre(vcx: &mut VisualTestContext, selector: &'static str) -> gpui::Point<gpui::Pixels> {
    let b = vcx.debug_bounds(selector);
    assert!(b.is_some(), "{selector} is not drawn");
    b.unwrap().center()
}

/// The key 5 opens the tab, which shows doze.hcl as written, every line of it, in the list.
#[gpui::test]
fn the_tab_shows_the_file_as_written(cx: &mut TestAppContext) {
    let (_src, root, vcx, dir) = setup(cx);
    let text = std::fs::read_to_string(dir.join("doze.hcl")).unwrap();
    vcx.update(|_, cx| {
        let o = root.read(cx).overview.read(cx);
        assert_eq!(o.view, View::Setup);
        let read = o.setup.read.as_ref().unwrap();
        assert_eq!(read.files.len(), 1);
        assert_eq!(read.files[0].name, "doze.hcl");
        assert_eq!(read.files[0].text, text);
        assert_eq!(read.files[0].lines.len(), text.lines().count());
        assert_eq!(o.setup.rows[0], Row::Head(0));
    });
    assert!(vcx.debug_bounds("setup-code").is_some());
    assert!(vcx.debug_bounds("setup-mistake").is_none());
}

/// Copy puts the whole file on the clipboard; a file saved again is read again while the tab shows; a line wider than
/// the window scrolls sideways (code never wraps: every row stays one line high).
#[gpui::test]
fn copy_takes_the_file_and_a_save_is_seen(cx: &mut TestAppContext) {
    let (_src, root, vcx, dir) = setup(cx);
    let at = centre(vcx, "setup-copy");
    vcx.simulate_click(at, Modifiers::default());
    let text = std::fs::read_to_string(dir.join("doze.hcl")).unwrap();
    let copied = vcx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(copied.as_deref(), Some(text.as_str()));

    std::fs::write(
        dir.join("doze.hcl"),
        format!("x = \"{}\"\n{text}\n# saved again\n", "w".repeat(400)),
    )
    .unwrap();
    vcx.executor().advance_clock(Duration::from_secs(2));
    draw(vcx);
    let last = vcx.update(|_, cx| {
        let o = root.read(cx).overview.read(cx);
        o.setup.read.as_ref().unwrap().files[0].text.clone()
    });
    assert!(last.ends_with("# saved again\n"), "not read again");
    let (wide, row) = vcx.update(|_, cx| {
        let o = root.read(cx).overview.read(cx);
        let st = o.setup.scroll.0.borrow();
        (
            f32::from(st.base_handle.max_offset().x),
            st.last_item_size
                .map(|s| f32::from(s.contents.height) / o.setup.rows.len() as f32),
        )
    });
    assert!(wide > 1000., "the list does not scroll sideways ({wide})");
    assert_eq!(row, Some(super::draw::ROW), "a row is not one line high");
}

/// doze.hcl that does not load: the loader's words over the file, its line marked in the gutter and scrolled to.
#[gpui::test]
fn the_mistake_marks_its_line(cx: &mut TestAppContext) {
    let (src, root, vcx, dir) = setup(cx);
    let text = std::fs::read_to_string(dir.join("doze.hcl")).unwrap();
    std::fs::write(
        dir.join("doze.hcl"),
        text.replacen("  port  = 8003\n", "  port  = \"eighty\"\n", 1),
    )
    .unwrap();
    let said = r#"{"ok":false,"error":{"code":"config_invalid","message":"the stack's config has a mistake —\n\nError: Unsuitable value type\n\n  on doze.hcl line 204, in app \"orders\":\n 204:   port  = \"eighty\"\n\nUnsuitable value: a number is required"}}"#;
    std::fs::write(dir.join("status.json"), said).unwrap();
    src.hub.refresh();
    vcx.executor().advance_clock(Duration::from_secs(3));
    vcx.update(|_, cx| root.update(cx, |r, cx| r.overview.update(cx, |o, cx| o.refresh(cx))));
    draw(vcx);
    vcx.update(|_, cx| {
        let o = root.read(cx).overview.read(cx);
        assert_eq!(o.setup_error().map(|c| c.line), Some(204));
        let row = o.mistake_row().unwrap();
        assert_eq!(o.setup.rows[row], Row::Code(0, 203));
        assert!(
            o.setup.read.as_ref().unwrap().files[0].lines[203]
                .text
                .contains("eighty")
        );
    });
    assert!(vcx.debug_bounds("setup-mistake").is_some());
}

/// A block's name opens that instance's page.
#[gpui::test]
fn a_block_name_opens_its_instance(cx: &mut TestAppContext) {
    let (_src, root, vcx, _dir) = setup(cx);
    vcx.update(|_, cx| {
        root.update(cx, |r, cx| {
            r.overview.update(cx, |o, _| {
                let (f, l) = {
                    let file = &o.setup.read.as_ref().unwrap().files[0];
                    let h = file.headers.iter().find(|h| h.name == "orders").unwrap();
                    (0, h.line)
                };
                let row = o
                    .setup
                    .rows
                    .iter()
                    .position(|r| *r == Row::Code(f, l))
                    .unwrap();
                o.setup
                    .scroll
                    .scroll_to_item(row, gpui::ScrollStrategy::Center);
            });
        });
    });
    draw(vcx);
    draw(vcx);
    let at = centre(vcx, "setup-open-orders");
    vcx.simulate_click(at, Modifiers::default());
    draw(vcx);
    let screen = vcx.update(|_, cx| root.read(cx).screen.clone());
    assert!(
        matches!(&screen, Screen::Instance(_, n) if n == "orders"),
        "{screen:?}"
    );
}
