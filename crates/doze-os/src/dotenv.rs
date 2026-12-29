//! The text of a `.env` file, read in one way wherever doze reads one (docs/doze-hcl.md).

use std::collections::BTreeMap;
use std::fs::Metadata;
use std::io;
use std::path::Path;

/// The names `text` sets, with their values. It never fails: a line that sets nothing is skipped.
// fuzz:parser fuzz_dotenv
#[must_use]
pub fn parse(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut rest = text.strip_prefix('\u{feff}').unwrap_or(text);
    while !rest.is_empty() {
        let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
        let Some((name, value)) = setting(line) else {
            rest = after;
            continue;
        };
        let from_value = rest.get(line.len() - value.len()..).unwrap_or_default();
        let (value, after) =
            quoted(from_value).unwrap_or_else(|| (unquoted(value).to_owned(), after));
        out.insert(name.to_owned(), value);
        rest = after;
    }
    out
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

/// What the file at `path` sets. `/dev/null` sets nothing, by whatever name it is reached.
///
/// # Errors
/// It is not there, may not be read, holds no text, or is no file: a named pipe would be waited for, and gives what is
/// written to it once. No error says a line of it.
pub fn read(path: &Path) -> io::Result<BTreeMap<String, String>> {
    let there = std::fs::metadata(path)?;
    if is_null(&there) {
        return Ok(BTreeMap::new());
    }
    if !there.is_file() {
        return Err(io::Error::other("it is not a regular file"));
    }
    of_bytes(std::fs::read(path)?)
}

/// What the text `all` sets.
///
/// # Errors
/// It is no text.
pub fn of_bytes(all: Vec<u8>) -> io::Result<BTreeMap<String, String>> {
    // The error of the library would quote what it stands beside.
    let text = String::from_utf8(all).map_err(|_| io::Error::other("it is not UTF-8 text"))?;
    Ok(parse(&text))
}

/// Whether `it` is the system's empty file.
#[must_use]
pub fn is_null(it: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
        it.file_type().is_char_device()
            && std::fs::metadata("/dev/null").is_ok_and(|null| null.rdev() == it.rdev())
    }
    #[cfg(not(unix))]
    {
        let _ = it;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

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
