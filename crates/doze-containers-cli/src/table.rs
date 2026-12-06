//! The list's table, drawn as the doze CLI draws its own: a header, rows; two spaces in front, three between
//! columns, the last column never padded, trailing spaces trimmed. Widths are the text's own, colour left out.

use crate::paint::Paint;
use doze_containers_view::Line;

/// A table: its titles and its rows of cells.
pub(crate) fn draw(header: &[&str], rows: &[Vec<Line>], p: Paint) -> String {
    let mut widths: Vec<usize> = header.iter().map(|h| h.chars().count()).collect();
    for cells in rows {
        for (w, c) in widths.iter_mut().zip(cells) {
            *w = (*w).max(c.width());
        }
    }
    let titles: Vec<(String, usize)> = header
        .iter()
        .map(|h| (p.bold(h).into_owned(), h.chars().count()))
        .collect();
    let mut out = row(&titles, &widths);
    for cells in rows {
        let painted: Vec<(String, usize)> = cells.iter().map(|c| (p.line(c), c.width())).collect();
        out.push('\n');
        out.push_str(&row(&painted, &widths));
    }
    out
}

fn row(cells: &[(String, usize)], widths: &[usize]) -> String {
    let last = cells.len().saturating_sub(1);
    let parts: Vec<String> = cells
        .iter()
        .enumerate()
        .map(|(i, (text, width))| {
            if i == last {
                return text.clone();
            }
            let w = widths.get(i).copied().unwrap_or(0);
            let mut s = text.clone();
            s.extend(std::iter::repeat_n(' ', w.saturating_sub(*width)));
            s
        })
        .collect();
    format!("  {}", parts.join("   ")).trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_ignore_colour_and_the_last_column_is_not_padded() {
        let rows = vec![
            vec![Line::new().good("●"), Line::of("db"), Line::of("held")],
            vec![Line::new().dim("·"), Line::of("cache"), Line::new()],
        ];
        assert_eq!(
            draw(&["", "NAME", "NOTE"], &rows, Paint::new(false)),
            "      NAME    NOTE\n  ●   db      held\n  ·   cache"
        );
        assert_eq!(
            draw(&["", "NAME"], &rows[..1], Paint::new(true)),
            "      \x1b[1mNAME\x1b[0m\n  \x1b[32m●\x1b[0m   db     held"
        );
    }
}
