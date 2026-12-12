//! One terminal's screen: the bytes a shell wrote go in ([`Screen::feed`]), what shows comes out ([`Screen::frame`]).
//! What the terminal must answer (a cursor report, its size, a colour) comes back from `feed`, to be sent to the
//! shell the way keys are.

use std::cell::Cell;
use std::rc::Rc;

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{Config, Term, TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, Processor, Rgb};

use crate::colour::Palette;
use crate::frame::{self, Frame};
use crate::keys::{self, Modes};

/// A screen's size: columns and rows, and a cell's size in pixels (a program may ask for the window's).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    pub cell_w: u16,
    pub cell_h: u16,
}

impl Size {
    /// The smallest screen: two columns, one row (a grid with none cannot be).
    #[must_use]
    pub fn at_least(self) -> Size {
        Size {
            cols: self.cols.max(2),
            rows: self.rows.max(1),
            ..self
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        usize::from(self.rows)
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.rows)
    }

    fn columns(&self) -> usize {
        usize::from(self.cols)
    }
}

/// What a press selects: characters, a word, whole lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Chars,
    Word,
    Line,
}

/// What the terminal hears from the grid: only what it must answer, gathered for [`Screen::feed`] to give back.
#[derive(Clone)]
struct Ears {
    said: Rc<Cell<Vec<u8>>>,
    size: Rc<Cell<Size>>,
    palette: Rc<Cell<Palette>>,
}

impl Ears {
    fn say(&self, text: &str) {
        let mut v = self.said.take();
        v.extend_from_slice(text.as_bytes());
        self.said.set(v);
    }
}

impl EventListener for Ears {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(text) => self.say(&text),
            Event::TextAreaSizeRequest(f) => {
                let s = self.size.get();
                self.say(&f(WindowSize {
                    num_lines: s.rows,
                    num_cols: s.cols,
                    cell_width: s.cell_w,
                    cell_height: s.cell_h,
                }));
            }
            Event::ColorRequest(n, f) => {
                let c = self.palette.get().by_number(n);
                self.say(&f(Rgb {
                    r: c.0,
                    g: c.1,
                    b: c.2,
                }));
            }
            // A title, the bell, the clipboard (OSC 52 is not honoured: a program in a container does not reach the
            // person's clipboard), a blink: nothing to answer.
            _ => {}
        }
    }
}

/// One terminal's screen and its scrollback.
pub struct Screen {
    term: Term<Ears>,
    parser: Processor,
    ears: Ears,
}

impl std::fmt::Debug for Screen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Screen")
            .field("size", &self.ears.size.get())
            .finish_non_exhaustive()
    }
}

impl Screen {
    /// An empty screen of `size` with `scrollback` lines kept above it, drawn in `palette`.
    #[must_use]
    pub fn new(size: Size, scrollback: usize, palette: Palette) -> Screen {
        let size = size.at_least();
        let ears = Ears {
            said: Rc::default(),
            size: Rc::new(Cell::new(size)),
            palette: Rc::new(Cell::new(palette)),
        };
        let config = Config {
            scrolling_history: scrollback,
            ..Config::default()
        };
        Screen {
            term: Term::new(config, &size, ears.clone()),
            parser: Processor::new(),
            ears,
        }
    }

    /// Takes what the shell wrote; gives back what the terminal answers, to send to the shell.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.parser.advance(&mut self.term, bytes);
        // A synchronised update (DECSET 2026) is shown at once: nothing here keeps time to end one later.
        if self.parser.sync_bytes_count() > 0 {
            self.parser.stop_sync(&mut self.term);
        }
        self.ears.said.take()
    }

    /// The size it is now.
    #[must_use]
    pub fn size(&self) -> Size {
        self.ears.size.get()
    }

    /// Changes the size; whether it changed (and the shell must be told).
    pub fn resize(&mut self, size: Size) -> bool {
        let size = size.at_least();
        let before = self.ears.size.replace(size);
        let moved = (before.cols, before.rows) != (size.cols, size.rows);
        if moved {
            self.term.resize(size);
        }
        moved
    }

    /// Draws in `palette` from now on.
    pub fn set_palette(&mut self, palette: Palette) {
        self.ears.palette.set(palette);
    }

    /// What shows now.
    #[must_use]
    pub fn frame(&self) -> Frame {
        let rows = usize::from(self.size().rows);
        frame::of(
            self.term.renderable_content(),
            rows,
            &self.ears.palette.get(),
        )
    }

    /// The modes a key's bytes depend on.
    #[must_use]
    pub fn modes(&self) -> Modes {
        let m = *self.term.mode();
        Modes {
            app_cursor: m.contains(TermMode::APP_CURSOR),
            bracketed_paste: m.contains(TermMode::BRACKETED_PASTE),
            alt_screen: m.contains(TermMode::ALT_SCREEN),
            alternate_scroll: m.contains(TermMode::ALTERNATE_SCROLL),
        }
    }

    /// The wheel moved `lines` (up is positive). The main screen scrolls its scrollback; a full-screen program that
    /// asked for it gets arrow keys instead, which are given back to send.
    pub fn wheel(&mut self, lines: i32) -> Vec<u8> {
        let m = self.modes();
        if m.alt_screen {
            return if m.alternate_scroll {
                keys::wheel_keys(lines, m)
            } else {
                Vec::new()
            };
        }
        self.term.scroll_display(Scroll::Delta(lines));
        Vec::new()
    }

    /// Back to the newest lines (a key was typed).
    pub fn to_bottom(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    /// ⌘K: the scrollback forgotten, and the line the cursor is on moved to the top with everything above it gone.
    /// A full-screen program's screen is left alone; it has no scrollback.
    pub fn clear(&mut self) {
        self.term.selection = None;
        if self.modes().alt_screen {
            return;
        }
        let rows = i32::from(self.size().rows);
        let grid = self.term.grid_mut();
        let up = grid.cursor.point.line.0.clamp(0, rows);
        if up > 0 {
            grid.scroll_up::<Color>(&(Line(0)..Line(rows)), usize::try_from(up).unwrap_or(0));
            grid.cursor.point.line = Line(0);
        }
        grid.clear_history();
        self.term.scroll_display(Scroll::Bottom);
    }

    fn point(&self, row: u16, col: u16) -> Point {
        let s = self.size();
        let at = Point::new(
            usize::from(row.min(s.rows.saturating_sub(1))),
            Column(usize::from(col.min(s.cols.saturating_sub(1)))),
        );
        viewport_to_point(self.term.grid().display_offset(), at)
    }

    /// A press at (`row`, `col`) of what shows, on the cell's `right` half: starts a selection of `pick`.
    pub fn select_from(&mut self, row: u16, col: u16, right: bool, pick: Pick) {
        let ty = match pick {
            Pick::Chars => SelectionType::Simple,
            Pick::Word => SelectionType::Semantic,
            Pick::Line => SelectionType::Lines,
        };
        let side = if right { Side::Right } else { Side::Left };
        self.term.selection = Some(Selection::new(ty, self.point(row, col), side));
    }

    /// The press moved to (`row`, `col`).
    pub fn select_to(&mut self, row: u16, col: u16, right: bool) {
        let at = self.point(row, col);
        if let Some(s) = self.term.selection.as_mut() {
            s.update(at, if right { Side::Right } else { Side::Left });
        }
    }

    /// No selection.
    pub fn unselect(&mut self) {
        self.term.selection = None;
    }

    /// The selected text, when something is selected.
    #[must_use]
    pub fn selected(&self) -> Option<String> {
        self.term.selection_to_string().filter(|s| !s.is_empty())
    }

    /// The bytes a paste of `text` sends: bracketed when the program asked (any end marker inside removed, so a
    /// paste cannot end the bracket early), newlines as Return.
    #[must_use]
    pub fn paste(&self, text: &str) -> Vec<u8> {
        keys::paste(text, self.modes().bracketed_paste)
    }
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
