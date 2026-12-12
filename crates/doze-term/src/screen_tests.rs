use super::*;
use crate::{Colour, Shape};

fn screen(cols: u16, rows: u16) -> Screen {
    Screen::new(
        Size {
            cols,
            rows,
            cell_w: 8,
            cell_h: 16,
        },
        100,
        Palette::default(),
    )
}

#[test]
fn text_and_the_cursor_show_where_the_shell_put_them() {
    let mut s = screen(20, 4);
    assert!(s.feed(b"root@web:/# ls\r\nbin  etc\r\n# ").is_empty());
    let f = s.frame();
    assert_eq!(f.text(), ["root@web:/# ls", "bin  etc", "#", ""]);
    let c = f.cursor.unwrap();
    assert_eq!((c.row, c.col, c.shape, c.wide), (2, 2, Shape::Block, false));
    s.feed(b"\x1b[?25l");
    assert_eq!(s.frame().cursor, None);
    s.feed(b"\x1b[?25h\x1b[6 q");
    assert_eq!(s.frame().cursor.unwrap().shape, Shape::Beam);
}

#[test]
fn colours_and_styles_make_runs() {
    let mut s = screen(30, 2);
    s.feed(b"a\x1b[31mred\x1b[0m \x1b[1;32mok\x1b[0m \x1b[7minv\x1b[0m \x1b[38;2;1;2;3mrgb\x1b[0m");
    let row = &s.frame().rows[0];
    let p = Palette::default();
    let texts: Vec<&str> = row.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(texts, ["a", "red", " ", "ok", " ", "inv", " ", "rgb"]);
    assert_eq!(row[1].fg, p.ansi[1]);
    assert_eq!((row[3].fg, row[3].bold), (p.ansi[10], true));
    assert_eq!((row[5].fg, row[5].bg), (p.bg, Some(p.fg)));
    assert_eq!(row[7].fg, Colour(1, 2, 3));
    assert_eq!((row[7].col, row[7].width), (12, 3));
}

#[test]
fn a_wide_character_is_its_own_run_two_columns_wide() {
    let mut s = screen(10, 1);
    s.feed("a漢b".as_bytes());
    let row = &s.frame().rows[0];
    let cells: Vec<(u16, u16, &str)> = row
        .iter()
        .map(|r| (r.col, r.width, r.text.as_str()))
        .collect();
    assert_eq!(cells, [(0, 1, "a"), (1, 2, "漢"), (3, 1, "b")]);
    s.feed(b"\x1b[1;2H");
    assert!(s.frame().cursor.unwrap().wide);
}

#[test]
fn what_the_terminal_answers_comes_back_from_feed() {
    let mut s = screen(80, 24);
    s.feed(b"\x1b[3;5H");
    assert_eq!(s.feed(b"\x1b[6n"), b"\x1b[3;5R");
    assert_eq!(s.feed(b"\x1b[18t"), b"\x1b[8;24;80t");
    assert_eq!(s.feed(b"\x1b]11;?\x07"), b"\x1b]11;rgb:0000/0000/0000\x07");
}

#[test]
fn scrollback_is_bounded_and_the_wheel_moves_through_it() {
    let mut s = screen(10, 3);
    for i in 0..300 {
        s.feed(format!("{i}\r\n").as_bytes());
    }
    assert_eq!(s.frame().text(), ["298", "299", ""]);
    s.wheel(2);
    let f = s.frame();
    assert_eq!((f.text()[0].as_str(), f.scrolled), ("296", 2));
    assert_eq!(f.cursor, None);
    s.wheel(1_000);
    assert_eq!(s.frame().scrolled, 100);
    assert_eq!(s.frame().text()[0], "198");
    s.to_bottom();
    assert_eq!(s.frame().scrolled, 0);
}

#[test]
fn on_a_full_screen_program_s_screen_the_wheel_sends_arrows_when_asked() {
    let mut s = screen(10, 3);
    s.feed(b"\x1b[?1049h");
    assert!(s.modes().alt_screen);
    assert_eq!(s.wheel(1), b"\x1b[A");
    s.feed(b"\x1b[?1h");
    assert_eq!(s.wheel(2), b"\x1bOA\x1bOA");
    s.feed(b"\x1b[?1007l");
    assert!(s.wheel(1).is_empty());
    s.feed(b"\x1b[?1049l");
    assert!(!s.modes().alt_screen);
}

#[test]
fn a_selection_is_copied_as_text() {
    let mut s = screen(20, 3);
    s.feed(b"hello world\r\nsecond line");
    s.select_from(0, 6, false, Pick::Chars);
    s.select_to(1, 5, true);
    assert_eq!(s.selected().as_deref(), Some("world\nsecond"));
    let f = s.frame();
    assert!(
        f.rows[0]
            .iter()
            .any(|r| r.selected && r.text.starts_with("world"))
    );
    s.select_from(1, 8, false, Pick::Word);
    assert_eq!(s.selected().as_deref(), Some("line"));
    s.select_from(0, 2, false, Pick::Line);
    assert_eq!(s.selected().as_deref(), Some("hello world\n"));
    s.unselect();
    assert_eq!(s.selected(), None);
    // Out of the screen is its edge.
    s.select_from(99, 99, true, Pick::Chars);
    s.select_to(0, 0, false);
    assert!(s.selected().is_some());
}

#[test]
fn clear_keeps_the_cursor_line_at_the_top_and_forgets_the_scrollback() {
    let mut s = screen(10, 4);
    for i in 0..10 {
        s.feed(format!("{i}\r\n").as_bytes());
    }
    s.feed(b"$ ab");
    s.clear();
    let f = s.frame();
    assert_eq!(f.text(), ["$ ab", "", "", ""]);
    assert_eq!(f.cursor.map(|c| (c.row, c.col)), Some((0, 4)));
    s.wheel(5);
    assert_eq!(s.frame().scrolled, 0);
    s.feed(b"c\r\nnext");
    assert_eq!(s.frame().text(), ["$ abc", "next", "", ""]);
}

#[test]
fn a_resize_says_whether_it_changed_and_never_goes_below_one_row() {
    let mut s = screen(10, 4);
    let same = s.size();
    assert!(!s.resize(same));
    assert!(s.resize(Size {
        cols: 0,
        rows: 0,
        ..same
    }));
    assert_eq!((s.size().cols, s.size().rows), (2, 1));
    s.feed(b"abcdef");
    assert_eq!(s.frame().rows.len(), 1);
    assert!(s.resize(Size {
        cols: 40,
        rows: 10,
        ..same
    }));
    assert_eq!(s.frame().rows.len(), 10);
    assert_eq!(s.feed(b"\x1b[18t"), b"\x1b[8;10;40t");
}

#[test]
fn a_paste_follows_the_program_s_bracketed_mode() {
    let mut s = screen(10, 2);
    assert_eq!(s.paste("a\nb"), b"a\rb");
    s.feed(b"\x1b[?2004h");
    assert_eq!(s.paste("a"), b"\x1b[200~a\x1b[201~");
}

#[test]
fn bytes_split_anywhere_read_the_same() {
    let whole = "\x1b[1;31mé漢\x1b[0m done\r\n".as_bytes();
    let mut a = screen(20, 2);
    a.feed(whole);
    let mut b = screen(20, 2);
    for byte in whole {
        b.feed(&[*byte]);
    }
    assert_eq!(a.frame(), b.frame());
}

#[test]
fn a_synchronised_update_shows_at_once() {
    let mut s = screen(10, 2);
    s.feed(b"\x1b[?2026hhi");
    assert_eq!(s.frame().text()[0], "hi");
}

#[test]
#[ignore = "a measurement: cargo test -p doze-term -- --ignored --nocapture"]
fn what_a_cell_and_a_full_scrollback_weigh() {
    let cell = std::mem::size_of::<alacritty_terminal::term::cell::Cell>();
    println!(
        "cell {cell} B; 5,000 lines of 160 columns {} MB",
        cell * 160 * 5_000 / 1_000_000
    );
}
