//! Just enough of a terminal to read what a full-screen program drew: the cursor moves, clears and printed
//! characters that ratatui's crossterm backend writes. Colours and modes are skipped. The live view redraws only
//! the cells that changed, so the bytes alone never hold a whole line; this gives the screen as a person sees it.
#![allow(dead_code)]

/// The screen after `bytes`, on a terminal `cols` by `rows`: its rows, each without the blanks at its end.
pub(crate) fn screen(bytes: &[u8], cols: usize, rows: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut grid = vec![vec![' '; cols]; rows];
    let (mut x, mut y) = (0usize, 0usize);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' if chars.peek() == Some(&'[') => {
                chars.next();
                let mut args = String::new();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        last = c;
                        break;
                    }
                    args.push(c);
                }
                let mut n = args.split(';').map(|a| a.parse::<usize>().unwrap_or(1));
                match last {
                    'H' => {
                        y = n.next().unwrap_or(1).saturating_sub(1).min(rows - 1);
                        x = n.next().unwrap_or(1).saturating_sub(1).min(cols - 1);
                    }
                    'J' => grid = vec![vec![' '; cols]; rows],
                    'K' => grid[y][x..].fill(' '),
                    _ => {}
                }
            }
            '\x1b' => {
                chars.next();
            }
            '\r' => x = 0,
            '\n' => y = (y + 1).min(rows - 1),
            c if !c.is_control() => {
                if x < cols {
                    grid[y][x] = c;
                }
                x += 1;
            }
            _ => {}
        }
    }
    grid.iter()
        .map(|row| row.iter().collect::<String>().trim_end().to_owned())
        .collect::<Vec<_>>()
        .join("\n")
}
