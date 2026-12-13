//! What doze.hcl says where an instance refers to another, in its own words: the line of a reference, or the whole
//! `after` (`CATALOG_URL = app.catalog.url`, `after = [module.db]`). The Grid's tooltips quote these (Go
//! `view/refs.go`): the file's words, not a paraphrase. The loader is their one reader; the app gets them through
//! `doze --json status`.

use crate::error::Sources;
use crate::model::Ref;
use crate::refs::Traversal;
use doze_hcl::decode::Attr;
use std::collections::BTreeMap;

/// The quotes of one instance, by the name it refers to; `after` holds its `after` attribute, when it has one.
pub type Quotes = BTreeMap<String, String>;

/// The quote of `r`, referred to by `t` in `file`: the reference's line. A name already quoted keeps its first.
pub(crate) fn reference(q: &mut Quotes, src: &dyn Sources, file: &str, t: &Traversal, r: &Ref) {
    if q.contains_key(&r.name) {
        return;
    }
    let line = src
        .source(file)
        .and_then(|s| {
            s.lines()
                .nth(usize::try_from(t.range.start.line).ok()?.checked_sub(1)?)
        })
        .unwrap_or("");
    q.insert(r.name.clone(), shorten(&one_line(line), &r.to_string()));
}

/// The quotes of `after`'s names: the whole attribute (a name the body already quotes keeps its line).
pub(crate) fn after(q: &mut Quotes, a: &Attr<'_>, refs: &[Ref]) {
    let text = a
        .src
        .text()
        .get(a.range.start.byte as usize..a.range.end.byte as usize)
        .map(one_line)
        .unwrap_or_default();
    q.entry("after".to_owned()).or_insert_with(|| text.clone());
    for r in refs {
        q.entry(r.name.clone())
            .or_insert_with(|| shorten(&text, &r.to_string()));
    }
}

/// A line of the file as a tooltip shows it: no comment, no trailing comma, the spaces that align it closed up.
pub fn one_line(s: &str) -> String {
    let s = match s.find(" #") {
        Some(i) if !s.get(..i).is_some_and(|h| h.contains('"')) => s.get(..i).unwrap_or(s),
        _ => s,
    };
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.strip_suffix(',').unwrap_or(&s);
    s.replace("[ ", "[").replace(" ]", "]")
}

/// A long line kept to its key and the reference in it: `DATABASE_URL = "…${module.postgres.address}…"`.
pub fn shorten(s: &str, reference: &str) -> String {
    const MOST: usize = 64;
    if s.chars().count() <= MOST {
        return s.to_owned();
    }
    let (key, expr) = s.split_once(" = ").unwrap_or(("", s));
    let Some(i) = expr.find(reference) else {
        let mut cut: String = s.chars().take(MOST - 1).collect();
        cut.push('…');
        return cut;
    };
    let tail = expr.get(i + reference.len()..).unwrap_or("");
    let more = tail
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        .count();
    let part = expr.get(i..i + reference.len() + more).unwrap_or(reference);
    let before = expr.get(..i).unwrap_or("");
    let part = if before.starts_with('"') || before.contains("${") {
        format!("\"…${{{part}}}…\"")
    } else {
        format!("…{part}…")
    };
    if key.is_empty() {
        part
    } else {
        format!("{key} = {part}")
    }
}

#[cfg(test)]
mod tests {
    use super::{one_line, shorten};

    #[test]
    fn lines_read_as_a_tooltip_shows_them() {
        assert_eq!(
            one_line("  CATALOG_URL   = app.catalog.url,   # the shelves"),
            "CATALOG_URL = app.catalog.url"
        );
        assert_eq!(
            one_line("after = [ task.a, task.b ]"),
            "after = [task.a, task.b]"
        );
        assert_eq!(one_line(r#"X = "a #b" # c"#), r#"X = "a #b" # c"#);
    }

    #[test]
    fn long_lines_keep_the_reference() {
        let long = r#"DATABASE_URL = "postgres://orders:orders@${module.postgres.address}/market?search_path=orders&sslmode=disable""#;
        assert_eq!(
            shorten(long, "module.postgres"),
            r#"DATABASE_URL = "…${module.postgres.address}…""#
        );
        assert_eq!(shorten("short = app.x", "app.x"), "short = app.x");
    }
}
