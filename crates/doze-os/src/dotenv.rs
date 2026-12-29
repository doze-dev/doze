//! The text of a `.env` file, read in one way wherever doze reads one (docs/doze-hcl.md).

use doze_order::Keyed as _;
use std::collections::BTreeMap;

/// The names `text` sets, with their values. It never fails: a line that sets nothing is skipped.
// fuzz:parser fuzz_dotenv
#[must_use]
pub fn parse(text: &str) -> BTreeMap<String, String> {
    let set = |(_, name, value): (usize, &str, String)| (name.to_owned(), value);
    lines(text).into_iter().map(set).keyed()
}

/// Each line that sets a name: its number, the name and the value.
fn lines(text: &str) -> Vec<(usize, &str, String)> {
    let mut out = Vec::new();
    let mut rest = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut number = 1;
    while !rest.is_empty() {
        let (at, before) = (number, rest);
        let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
        let Some((name, value)) = setting(line) else {
            rest = after;
            number += 1;
            continue;
        };
        let from_value = rest.get(line.len() - value.len()..).unwrap_or_default();
        let (value, after) =
            quoted(from_value).unwrap_or_else(|| (unquoted(value).to_owned(), after));
        out.push((at, name, value));
        rest = after;
        let read = before.len() - rest.len();
        number += before.get(..read).unwrap_or_default().matches('\n').count();
    }
    out
}

/// Whether `name`, which a file gives `value`, may be said and written down. A file may have a line that is none of
/// `NAME=value`, and has an `=` all the same: a bare `postgres://admin:secret@db/app?sslmode=require`, or the end of a key in
/// base64 whose other lines have none. What stands before the `=` is then a secret, or a part of one.
#[must_use]
pub fn may_be_said(name: &str, value: &str) -> bool {
    let starts = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let as_base64_ends = match value {
        "=" => true,
        "" => !name.contains('_') && name.contains(|c: char| c.is_ascii_lowercase()),
        _ => false,
    };
    starts && name.chars().all(word) && !as_base64_ends
}

/// The names of `vars`, names with their values, as they are said of a file that has `text` now; of a line that is no
/// `NAME=value` ([`may_be_said`]) where it is, and never what it says. The one place that puts such names into words.
#[must_use]
pub fn said<'a>(vars: impl IntoIterator<Item = (&'a str, &'a str)>, text: &str) -> String {
    let (names, others): (Vec<_>, Vec<_>) = vars
        .into_iter()
        .partition(|(name, value)| may_be_said(name, value));
    let mut all: Vec<String> = names.iter().map(|(name, _)| (*name).to_owned()).collect();
    if !others.is_empty() {
        let odd = lines(text)
            .into_iter()
            .filter(|(_, name, value)| !may_be_said(name, value));
        let at: Vec<String> = odd.map(|(at, ..)| at.to_string()).collect();
        all.push(match at.as_slice() {
            [] => "a line that is not NAME=value".to_owned(),
            [one] => format!("line {one}, which is not NAME=value"),
            [many @ .., last] => format!(
                "lines {} and {last}, which are not NAME=value",
                many.join(", ")
            ),
        });
    }
    all.join(", ")
}

/// The name a line sets, and everything after its `=`.
fn setting(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    if line.starts_with('#') {
        return None;
    }
    let (name, value) = line.split_once('=')?;
    let name = match name.strip_prefix("export") {
        Some(n) if n.starts_with(char::is_whitespace) => n,
        _ => name,
    }
    .trim();
    (!name.is_empty() && !name.contains(char::is_whitespace)).then_some((name, value))
}

/// The quoted value `text` starts with, and what follows its last line. `None` when it starts with no quote, or the
/// quote is not closed at the end of a line.
fn quoted(text: &str) -> Option<(String, &str)> {
    let text = text.trim_start_matches([' ', '\t']);
    let quote = text.chars().next().filter(|c| ['"', '\''].contains(c))?;
    let mut value = String::new();
    let mut chars = text.get(1..)?.chars();
    loop {
        match chars.next()? {
            c if c == quote => break,
            '\\' if quote == '"' => match chars.next()? {
                'n' => value.push('\n'),
                'r' => value.push('\r'),
                't' => value.push('\t'),
                c @ ('"' | '\\') => value.push(c),
                c => value.extend(['\\', c]),
            },
            '\r' if chars.as_str().starts_with('\n') => {}
            c => value.push(c),
        }
    }
    let (line, after) = chars
        .as_str()
        .split_once('\n')
        .unwrap_or((chars.as_str(), ""));
    let line = line.trim();
    (line.is_empty() || line.starts_with('#')).then_some((value, after))
}

/// A line's value as text: without its comment, and without a pair of quotes around all of it.
fn unquoted(value: &str) -> &str {
    let comment = value
        .char_indices()
        .zip(value.chars().skip(1))
        .find(|((_, before), c)| *c == '#' && [' ', '\t'].contains(before));
    let end = comment.map_or(value.len(), |((at, _), _)| at);
    let value = value.get(..end).unwrap_or(value).trim();
    let inside = |q: char| value.strip_prefix(q)?.strip_suffix(q);
    inside('"').or_else(|| inside('\'')).unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::{may_be_said, parse, said};

    #[test]
    fn a_line_that_is_no_setting_is_said_by_its_number() {
        let text = "\u{feff}A=1\nKEY=\"one\ntwo\"\n\npostgres://admin:hunter5@db/app?sslmode=require\r\n# no\nnothing\nhUnter7Zz==\nhUnter8Zz=\nLAST=\n";
        let vars = parse(text);
        let all = vars.iter().map(|(k, v)| (k.as_str(), v.as_str()));
        let words = said(all.clone(), text);
        assert_eq!(
            words,
            "A, KEY, LAST, lines 5, 8 and 9, which are not NAME=value"
        );
        // The file has another text by now.
        let gone = said(all, "A=1\n");
        assert_eq!(gone, "A, KEY, LAST, a line that is not NAME=value");
        assert_eq!(
            said([("x:y", "1")], "x:y=1"),
            "line 1, which is not NAME=value"
        );
    }

    #[test]
    fn which_names_may_be_said() {
        for (name, value) in [("A", ""), ("_a9", "x"), ("apiKey", "x"), ("next_url", "")] {
            assert!(may_be_said(name, value), "{name}");
        }
        for (name, value) in [
            ("", "x"),
            ("9A", "x"),
            ("a.b", "x"),
            ("a-b", "x"),
            ("ß", "x"),
            ("QUJD", "="),
            ("Zm9v", ""),
        ] {
            assert!(!may_be_said(name, value), "{name}");
        }
    }

    /// `text` sets these and nothing else.
    fn sets(text: &str, want: &[(&str, &str)]) {
        let got = parse(text);
        let mut got: Vec<_> = got.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let mut want = want.to_vec();
        want.sort_unstable();
        got.sort_unstable();
        assert_eq!(got, want, "{text:?}");
    }

    #[test]
    fn a_line_sets_a_name() {
        sets(
            "A=1\n B = two words \nC=x=y\n",
            &[("A", "1"), ("B", "two words"), ("C", "x=y")],
        );
        sets(
            "no equals\n=1\nTWO NAMES=1\n\n   \nLAST=1",
            &[("LAST", "1")],
        );
        sets("A=1\nA=2\n", &[("A", "2")]);
        sets("A=\nB=\"\"\nC=''\n", &[("A", ""), ("B", ""), ("C", "")]);
    }

    #[test]
    fn export_and_line_ends_and_a_byte_order_mark() {
        sets(
            "\u{feff}export A=1\r\nexport\tB=\"2\"\r\nexported=3\r\n",
            &[("A", "1"), ("B", "2"), ("exported", "3")],
        );
        sets("export A\nexport =1\n", &[]);
    }

    #[test]
    fn a_comment_needs_a_space_before_it() {
        sets(
            "# A=1\n  # B=1\nC=16 # the version\nD=a#b\nE=#fff\nF= # nothing\nG=x\t# tab\nH=x #\n",
            &[
                ("C", "16"),
                ("D", "a#b"),
                ("E", "#fff"),
                ("F", ""),
                ("G", "x"),
                ("H", "x"),
            ],
        );
        sets(
            "A=\"a # b\" # c\nB='a # b' # c\n",
            &[("A", "a # b"), ("B", "a # b")],
        );
    }

    #[test]
    fn what_quotes_do() {
        sets(r#"A='a\n$B "c"'"#, &[("A", r#"a\n$B "c""#)]);
        sets(
            r#"A="1\n2\t3\r\"q\" \\ \d $B ${C}""#,
            &[("A", "1\n2\t3\r\"q\" \\ \\d $B ${C}")],
        );
        // Without quotes a backslash is a backslash.
        sets(r"A=C:\new", &[("A", r"C:\new")]);
        sets("A=' x '\n", &[("A", " x ")]);
    }

    #[test]
    fn a_quoted_value_goes_on_over_lines() {
        sets(
            "KEY=\"-----BEGIN\r\nMII=\r\n-----END\"\r\nB=1\r\n",
            &[("KEY", "-----BEGIN\nMII=\n-----END"), ("B", "1")],
        );
        sets(
            "A='one\n# two\n'\nB=1\n",
            &[("A", "one\n# two\n"), ("B", "1")],
        );
    }

    /// Such a line does not take the lines after it with it.
    #[test]
    fn a_quote_that_is_not_closed_is_text() {
        sets(
            "A=\"open\nB=\"x\"\nC=it's\nD='tis\n",
            &[("A", "\"open"), ("B", "x"), ("C", "it's"), ("D", "'tis")],
        );
        sets(
            "J=\"{\"a\": 1}\"\nK=\"a\" \"b\"\n",
            &[("J", "{\"a\": 1}"), ("K", "a\" \"b")],
        );
    }
}
