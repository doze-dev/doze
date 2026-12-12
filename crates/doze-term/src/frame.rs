//! What shows of a screen now: its rows as runs of one style each, and the cursor. Made from the grid each time a
//! screen is drawn; the app paints it and keeps nothing of it.

use alacritty_terminal::grid::Indexed;
use alacritty_terminal::index::Point;
use alacritty_terminal::term::RenderableContent;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::CursorShape;

use crate::colour::{Colour, Palette, resolve};

/// One stretch of a row drawn in one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The column it starts at.
    pub col: u16,
    /// How many columns it covers (a wide character covers two).
    pub width: u16,
    pub text: String,
    pub fg: Colour,
    /// Its ground, when it is not the screen's.
    pub bg: Option<Colour>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Inside the person's selection.
    pub selected: bool,
}

/// How the cursor is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Block,
    Beam,
    Underline,
}

/// Where the cursor shows, when it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub row: u16,
    pub col: u16,
    pub shape: Shape,
    /// Over a wide character: two columns wide.
    pub wide: bool,
}

/// What shows: every row of the screen, top first, and the cursor.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Frame {
    pub rows: Vec<Vec<Run>>,
    pub cursor: Option<Cursor>,
    /// How many lines up the person has scrolled (0: at the newest).
    pub scrolled: usize,
}

impl Frame {
    /// The rows as plain text, trailing spaces dropped: for tests and for reading a screen.
    #[must_use]
    pub fn text(&self) -> Vec<String> {
        self.rows
            .iter()
            .map(|r| {
                let mut line = String::new();
                for run in r {
                    while line.chars().count() < usize::from(run.col) {
                        line.push(' ');
                    }
                    line.push_str(&run.text);
                }
                line.trim_end().to_owned()
            })
            .collect()
    }
}

/// A cell's look: what decides whether it joins the run before it.
#[derive(PartialEq)]
struct Look {
    fg: Colour,
    bg: Option<Colour>,
    flags: (bool, bool, bool, bool),
    selected: bool,
}

fn look(
    cell: &Cell,
    p: &Palette,
    set: &alacritty_terminal::term::color::Colors,
    selected: bool,
) -> Look {
    let f = cell.flags;
    let bold = f.contains(Flags::BOLD);
    let mut fg = resolve(cell.fg, set, p, bold);
    let mut bg = resolve(cell.bg, set, p, false);
    if f.contains(Flags::INVERSE) {
        std::mem::swap(&mut fg, &mut bg);
    }
    if f.contains(Flags::DIM) {
        fg = fg.toward(bg, 0.35);
    }
    if f.contains(Flags::HIDDEN) {
        fg = bg;
    }
    Look {
        fg,
        bg: (bg != p.bg).then_some(bg),
        flags: (
            bold,
            f.contains(Flags::ITALIC),
            f.intersects(Flags::ALL_UNDERLINES),
            f.contains(Flags::STRIKEOUT),
        ),
        selected,
    }
}

fn run(col: usize, l: Look, c: &Cell) -> Run {
    let mut text = String::new();
    text.push(shown(c.c));
    text.extend(c.zerowidth().unwrap_or_default());
    let (bold, italic, underline, strike) = l.flags;
    Run {
        col: u16::try_from(col).unwrap_or(u16::MAX),
        width: if c.flags.contains(Flags::WIDE_CHAR) {
            2
        } else {
            1
        },
        text,
        fg: l.fg,
        bg: l.bg,
        bold,
        italic,
        underline,
        strike,
        selected: l.selected,
    }
}

fn same(r: &Run, l: &Look) -> bool {
    r.fg == l.fg
        && r.bg == l.bg
        && (r.bold, r.italic, r.underline, r.strike) == l.flags
        && r.selected == l.selected
}

/// A cell's character as drawn: a tab the shell wrote is a space on screen.
fn shown(c: char) -> char {
    if c == '\t' { ' ' } else { c }
}

/// The frame of `content`, `rows` lines of it, in the palette `p`.
pub(crate) fn of(content: RenderableContent<'_>, rows: usize, p: &Palette) -> Frame {
    let offset = content.display_offset;
    let mut out: Vec<Vec<Run>> = vec![Vec::new(); rows];
    let (sel, set) = (content.selection, content.colors);
    let mut cursor = cursor(&content.cursor, offset, rows);
    let at = content.cursor.point;
    let mut last_wide = false;
    for Indexed { point, cell } in content.display_iter {
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        let Some(row) = viewport_row(point, offset).and_then(|r| out.get_mut(r)) else {
            continue;
        };
        let selected = sel.is_some_and(|s| s.contains(point));
        let l = look(cell, p, set, selected);
        let wide = cell.flags.contains(Flags::WIDE_CHAR);
        if wide
            && point == at
            && let Some(c) = cursor.as_mut()
        {
            c.wide = true;
        }
        let joins = !wide && !last_wide;
        last_wide = wide;
        match row.last_mut() {
            Some(last) if joins && same(last, &l) => {
                last.text.push(shown(cell.c));
                last.text.extend(cell.zerowidth().unwrap_or_default());
                last.width += 1;
            }
            _ => row.push(run(point.column.0, l, cell)),
        }
    }
    for row in &mut out {
        trim(row);
    }
    Frame {
        rows: out,
        cursor,
        scrolled: offset,
    }
}

/// Spaces on the screen's own ground at a row's end are not drawn.
fn trim(row: &mut Vec<Run>) {
    while let Some(last) = row.last_mut() {
        if last.bg.is_some() || last.selected || last.underline || last.strike {
            return;
        }
        let kept = last.text.trim_end_matches(' ').len();
        if kept > 0 {
            let cut = last.text.len() - kept;
            last.text.truncate(kept);
            last.width = last.width.saturating_sub(u16::try_from(cut).unwrap_or(0));
            return;
        }
        row.pop();
    }
}

fn viewport_row(point: Point, offset: usize) -> Option<usize> {
    usize::try_from(point.line.0 + i32::try_from(offset).ok()?).ok()
}

fn cursor(
    c: &alacritty_terminal::term::RenderableCursor,
    offset: usize,
    rows: usize,
) -> Option<Cursor> {
    let shape = match c.shape {
        CursorShape::Block | CursorShape::HollowBlock => Shape::Block,
        CursorShape::Beam => Shape::Beam,
        CursorShape::Underline => Shape::Underline,
        CursorShape::Hidden => return None,
    };
    let row = viewport_row(c.point, offset).filter(|r| *r < rows)?;
    Some(Cursor {
        row: u16::try_from(row).ok()?,
        col: u16::try_from(c.point.column.0).ok()?,
        shape,
        wide: false,
    })
}
