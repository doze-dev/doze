//! The painted source cut into lines as drawn (tabs to the next four columns, no line ends, no byte order mark), and a
//! rough painter for what the scanner gave up on.

use std::ops::Range;

use super::paint::{Header, Ink, Line, RawHeader};

/// A tab stops every this many columns.
const TAB: usize = 4;

/// `src`'s lines, each with the marks over it, and the headers placed on their lines.
pub(super) fn split(
    src: &str,
    marks: &[(Range<usize>, Ink)],
    heads: &[RawHeader],
) -> (Vec<Line>, Vec<Header>) {
    let mut lines = Vec::new();
    let mut maps = Vec::new();
    let mut starts = Vec::new();
    let mut cursor = 0;
    let mut at = 0;
    for raw in src.split('\n') {
        let end = at + raw.len();
        let body = raw.strip_suffix('\r').unwrap_or(raw);
        let (text, map) = layout(body);
        while marks.get(cursor).is_some_and(|(r, _)| r.end <= at) {
            cursor += 1;
        }
        let mut spans: Vec<(Range<usize>, Ink)> = Vec::new();
        for (r, ink) in marks.iter().skip(cursor) {
            if r.start >= end {
                break;
            }
            let (a, b) = (
                r.start.max(at) - at,
                r.end.min(at + body.len()).saturating_sub(at),
            );
            let (Some(a), Some(b)) = (map.get(a).copied(), map.get(b).copied()) else {
                continue;
            };
            if b > a && *ink != Ink::Plain {
                spans.push((a..b, *ink));
            }
        }
        lines.push(Line { text, spans });
        maps.push(map);
        starts.push(at);
        at = end + 1;
    }
    // A file's last line end ends a line; it does not start one (an editor counts 322 lines, not 323).
    if src.ends_with('\n') && lines.len() > 1 {
        lines.pop();
        maps.pop();
        starts.pop();
    }
    let headers = heads
        .iter()
        .filter_map(|(r, kind, name)| {
            let line = starts.partition_point(|s| *s <= r.start).checked_sub(1)?;
            let (s, map) = (starts.get(line)?, maps.get(line)?);
            let a = *map.get(r.start - s)?;
            let b = *map.get(r.end.saturating_sub(*s))?;
            Some(Header {
                line,
                kind: kind.clone(),
                name: name.clone(),
                at: a..b,
            })
        })
        .collect();
    (lines, headers)
}

/// A line as drawn, and where each of its bytes (and its end) lands in it. A byte inside a character lands where the
/// character starts.
fn layout(body: &str) -> (String, Vec<usize>) {
    let mut text = String::with_capacity(body.len());
    let mut map = vec![0; body.len() + 1];
    let mut col = 0;
    for (i, c) in body.char_indices() {
        for j in i..i + c.len_utf8() {
            if let Some(m) = map.get_mut(j) {
                *m = text.len();
            }
        }
        match c {
            '\t' => {
                let n = TAB - col % TAB;
                text.extend(std::iter::repeat_n(' ', n));
                col += n;
            }
            '\u{feff}' => {}
            c => {
                text.push(c);
                col += 1;
            }
        }
    }
    if let Some(m) = map.last_mut() {
        *m = text.len();
    }
    (text, map)
}

/// Marks for the bytes `range` of `src` the scanner could not read: line by line, a comment from `#` or `//`, quoted
/// strings, numbers, and a name before `=` as a key. Good enough to read by; never more than colour.
pub(super) fn rough(src: &[u8], range: Range<usize>) -> Vec<(Range<usize>, Ink)> {
    let mut out = Vec::new();
    let mut i = range.start;
    let mut line_start = true;
    while i < range.end {
        let Some(&b) = src.get(i) else { break };
        let rest = src.get(i..range.end).unwrap_or_default();
        let eol = rest
            .iter()
            .position(|c| *c == b'\n')
            .map_or(range.end, |n| i + n);
        let run = |pred: fn(u8) -> bool| rest.iter().take_while(|c| pred(**c)).count();
        let n = match b {
            b'\n' => {
                line_start = true;
                i += 1;
                continue;
            }
            b' ' | b'\t' | b'\r' => {
                i += 1;
                continue;
            }
            b'#' => mark(&mut out, i, eol, Ink::Comment),
            b'/' if rest.get(1) == Some(&b'/') => mark(&mut out, i, eol, Ink::Comment),
            b'"' => {
                let close = rest.iter().skip(1).position(|c| *c == b'"' || *c == b'\n');
                let end = close.map_or(eol, |n| (i + n + 2).min(eol));
                mark(&mut out, i, end, Ink::Str)
            }
            b'0'..=b'9' => {
                let n = run(|c| c.is_ascii_alphanumeric() || c == b'.');
                mark(&mut out, i, i + n, Ink::Num)
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let n = run(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-');
                let after = rest.get(n..).unwrap_or_default();
                let after = after.iter().skip_while(|c| **c == b' ' || **c == b'\t');
                let key = line_start && after.copied().next() == Some(b'=');
                let ink = if key { Ink::Key } else { Ink::Plain };
                mark(&mut out, i, i + n, ink)
            }
            _ => 1,
        };
        line_start = false;
        i += n.max(1);
    }
    out
}

/// Marks `start..end` with `ink`; how many bytes that is.
fn mark(out: &mut Vec<(Range<usize>, Ink)>, start: usize, end: usize, ink: Ink) -> usize {
    if end > start {
        out.push((start..end, ink));
    }
    end.saturating_sub(start)
}
