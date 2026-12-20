//! The list's table, drawn as the doze CLI draws its own: a header, rows; two spaces in front, three between
//! columns, the last column never padded, trailing spaces trimmed. Widths are the text's own, colour left out.
//! In a terminal too narrow for it, columns give way in the order the table names, so that no row wraps; a pipe
//! and `-o plain` get every column whole.

use crate::paint::Paint;
use doze_containers_view::Line;
use doze_containers_view::text::middle;

/// Between two columns.
const GAP: usize = 3;

/// One thing a table gives up to fit, by the column's title.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Give {
    /// The column is cut to at most this width, its ends kept.
    Cut(&'static str, usize),
    /// The column goes.
    Drop(&'static str),
}

/// A table: its titles and its rows of cells.
pub(crate) fn draw(header: &[&str], rows: &[Vec<Line>], p: Paint, gives: &[Give]) -> String {
    grouped(header, rows, p, gives, &[])
}

/// The same, with a ruled heading before the row each of `heads` names.
pub(crate) fn grouped(
    header: &[&str],
    rows: &[Vec<Line>],
    p: Paint,
    gives: &[Give],
    heads: &[(usize, String)],
) -> String {
    let (shown, widths) = shape(header, rows, p.width, gives);
    let titles: Vec<(String, usize)> = shown
        .iter()
        .filter_map(|i| header.get(*i))
        .map(|h| (p.bold(h).into_owned(), h.chars().count()))
        .collect();
    let mut out = row(&titles, &widths);
    let across = widths
        .iter()
        .map(|w| w + GAP)
        .sum::<usize>()
        .saturating_sub(GAP);
    for (at, cells) in rows.iter().enumerate() {
        if let Some((_, name)) = heads.iter().find(|(i, _)| *i == at) {
            let rule = "─".repeat(across.saturating_sub(name.chars().count() + 1));
            out.push_str(&format!("\n  {} {}", p.bold(name), p.dim(&rule)));
        }
        let painted: Vec<(String, usize)> = shown
            .iter()
            .zip(&widths)
            .filter_map(|(i, w)| cells.get(*i).map(|c| fitted(c, *w)))
            .map(|c| (p.line(&c), c.width()))
            .collect();
        out.push('\n');
        out.push_str(&row(&painted, &widths));
    }
    out
}

/// A cell in its column's width: one run of text keeps both its ends, several are cut at the end.
fn fitted(cell: &Line, width: usize) -> Line {
    match cell.0.as_slice() {
        _ if cell.width() <= width => cell.clone(),
        [one] => Line::new().span(one.tone, middle(&one.text, width)),
        _ => cell.clone().cut(width),
    }
}

/// Which columns are shown, and how wide each is, in a window `room` wide (every column whole with none).
fn shape(
    header: &[&str],
    rows: &[Vec<Line>],
    room: Option<usize>,
    gives: &[Give],
) -> (Vec<usize>, Vec<usize>) {
    let mut widths: Vec<usize> = header.iter().map(|h| h.chars().count()).collect();
    for cells in rows {
        for (w, c) in widths.iter_mut().zip(cells) {
            *w = (*w).max(c.width());
        }
    }
    let whole = widths.clone();
    let mut shown: Vec<usize> = (0..header.len()).collect();
    let at = |title: &str| header.iter().position(|h| *h == title);
    let used = |shown: &[usize], widths: &[usize]| {
        let columns = shown.iter().filter_map(|i| widths.get(*i));
        2 + columns.map(|w| w + GAP).sum::<usize>().saturating_sub(GAP)
    };
    for give in gives {
        if room.is_none_or(|room| used(&shown, &widths) <= room) {
            break;
        }
        match *give {
            Give::Cut(title, least) => {
                if let Some(w) = at(title).and_then(|i| widths.get_mut(i)) {
                    *w = (*w).min(least);
                }
            }
            Give::Drop(title) => shown.retain(|i| Some(*i) != at(title)),
        }
    }
    // What a later column freed goes back to the ones cut before it, in the order they were cut.
    for give in gives {
        let Give::Cut(title, _) = *give else { continue };
        let Some(i) = at(title).filter(|i| shown.contains(i)) else {
            continue;
        };
        let spare = room.map_or(0, |room| room.saturating_sub(used(&shown, &widths)));
        if let (Some(w), Some(most)) = (widths.get_mut(i), whole.get(i)) {
            *w = (*w + spare).min(*most);
        }
    }
    let widths = shown
        .iter()
        .filter_map(|i| widths.get(*i).copied())
        .collect();
    (shown, widths)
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
            draw(&["", "NAME", "NOTE"], &rows, Paint::new(false), &[]),
            "      NAME    NOTE\n  ●   db      held\n  ·   cache"
        );
        assert_eq!(
            draw(&["", "NAME"], &rows[..1], Paint::new(true), &[]),
            "      \x1b[1mNAME\x1b[0m\n  \x1b[38;5;35m●\x1b[0m   db"
        );
    }

    #[test]
    fn a_narrow_window_cuts_a_long_name_then_drops_columns_and_never_wraps() {
        let rows = vec![vec![
            Line::of("payments-reconciliation-service"),
            Line::of("awake"),
            Line::of("shop · compose"),
        ]];
        let header = ["NAME", "STATE", "PART OF"];
        let gives = [Give::Cut("NAME", 16), Give::Drop("PART OF")];
        let at = |width| {
            draw(
                &header,
                &rows,
                Paint::new(false).fitted(Some(width)),
                &gives,
            )
        };
        assert!(at(80).contains("payments-reconciliation-service"));
        assert!(at(50).contains("payments-re…ion-service   awake   shop · compose"));
        assert_eq!(
            at(30),
            "  NAME                   STATE\n  payments-r…n-service   awake"
        );
        assert!(
            at(50)
                .lines()
                .chain(at(30).lines())
                .all(|l| l.chars().count() <= 50)
        );
    }
}
