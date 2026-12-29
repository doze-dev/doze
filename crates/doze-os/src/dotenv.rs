//! The text of a `.env` file, read in one way wherever doze reads one (docs/doze-hcl.md).

use doze_order::{Distinct as _, Keyed as _};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::Metadata;
use std::io::{self, Read as _};
use std::path::Path;

/// The names `text` sets, with their values. It never fails: a line that sets nothing is skipped.
// fuzz:parser fuzz_dotenv
#[must_use]
pub fn parse(text: &str) -> BTreeMap<String, String> {
    let set = |l: Line<'_>| (l.name.to_owned(), l.value);
    lines(text).into_iter().map(set).keyed()
}

/// A line that sets a name.
struct Line<'t> {
    number: usize,
    name: &'t str,
    value: String,
    /// The value stands after a space.
    apart: bool,
}

impl Line<'_> {
    fn may_be_said(&self) -> bool {
        !self.apart && may_be_said(self.name, &self.value)
    }
}

fn lines(text: &str) -> Vec<Line<'_>> {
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
        let apart = value.starts_with([' ', '\t']);
        let from_value = rest.get(line.len() - value.len()..).unwrap_or_default();
        let (value, after) =
            quoted(from_value).unwrap_or_else(|| (unquoted(value).to_owned(), after));
        out.push(Line {
            number: at,
            name,
            value,
            apart,
        });
        rest = after;
        let read = before.len() - rest.len();
        number += before.get(..read).unwrap_or_default().matches('\n').count();
    }
    out
}

/// In the place of a name that is not said ([`may_be_said`]).
pub const UNSAID: &str = "a line (not shown, it may be a secret)";

/// Whether `name`, which a file gives `value`, may be said and written down. A file may have a line that is none of
/// `NAME=value`, and has an `=` all the same: a bare `postgres://admin:secret@db/app?sslmode=require`, or the last line of a
/// key, which ends in an `=` or two and in what stood after the key where it was copied (a quote, a comma, `// a note`). What stands
/// before the `=` is then a secret, or a part of one. So the value has to have a letter or a digit, and not begin with a sign
/// that ends a text; a variable that is set to nothing is not said either, for it looks the same.
#[must_use]
pub fn may_be_said(name: &str, value: &str) -> bool {
    let starts = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let ends_a_text =
        |c: char| "=\"'`,;:&|?\\)]}<>#*".contains(c) || c.is_control() || c.is_whitespace();
    let is_a_value = value.contains(|c: char| c.is_ascii_alphanumeric())
        && !value.starts_with(ends_a_text)
        && !["-----", "//"].iter().any(|s| value.starts_with(s));
    starts && name.chars().all(word) && is_a_value
}

/// The names that `text` sets on a line which is not said: as [`may_be_said`], and where the value stands after a space, for so
/// does what somebody noted behind a key.
#[must_use]
pub fn unsaid(text: &str) -> BTreeSet<String> {
    let lines = lines(text).into_iter().filter(|l| !l.may_be_said());
    lines.map(|l| l.name.to_owned()).distinct()
}

/// The names of `vars`, names with their values, as they are said of a file that has `text` now; of a line that may
/// be part of a secret ([`unsaid`]) where it is, and never what it says. The one place that puts such names into words.
#[must_use]
pub fn said<'a>(vars: impl IntoIterator<Item = (&'a str, &'a str)>, text: &str) -> String {
    let (lines, unsaid) = (lines(text), unsaid(text));
    // Of one that is gone nobody knows any more whether a space was before it.
    let gone = |name: &str| !lines.iter().any(|l| l.name == name);
    let (names, others): (Vec<_>, Vec<_>) = vars.into_iter().partition(|(name, value)| {
        let words = value.contains([' ', '\t']);
        may_be_said(name, value) && !unsaid.contains(*name) && !(words && gone(name))
    });
    let mut all: Vec<String> = names.iter().map(|(name, _)| (*name).to_owned()).collect();
    if !others.is_empty() {
        let odd = lines.iter().filter(|l| !l.may_be_said());
        let odd = odd.filter(|l| others.iter().any(|(name, _)| *name == l.name));
        let at: Vec<String> = odd.map(|l| l.number.to_string()).collect();
        all.push(match at.as_slice() {
            [] => UNSAID.to_owned(),
            [one] => format!("line {one} (not shown, it may be a secret)"),
            [many @ .., last] => format!(
                "lines {} and {last} (not shown, they may be secrets)",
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

/// What the file at `path` sets ([`text_of`]).
///
/// # Errors
/// Its text cannot be had.
pub fn read(path: &Path) -> io::Result<BTreeMap<String, String>> {
    Ok(parse(&text_of(path)?))
}

/// The text of the file at `path`. `/dev/null` has none, by whatever name it is reached.
///
/// # Errors
/// It is not there, may not be read, holds no text, or is no file: a named pipe would be waited for, and gives what is
/// written to it once. No error says a line of it.
pub fn text_of(path: &Path) -> io::Result<String> {
    let there = std::fs::metadata(path)?;
    if is_null(&there) {
        return Ok(String::new());
    }
    if !there.is_file() {
        return Err(io::Error::other("it is not a regular file"));
    }
    let mut all = Vec::new();
    // Without waiting, should a pipe have come in its place since.
    crate::fs::open_lock_to_look(path)?.read_to_end(&mut all)?;
    as_text(all)
}

fn as_text(all: Vec<u8>) -> io::Result<String> {
    // The error of the library would quote what it stands beside.
    String::from_utf8(all).map_err(|_| io::Error::other("it is not UTF-8 text"))
}

/// What the text `all` sets.
///
/// # Errors
/// It is no text.
pub fn of_bytes(all: Vec<u8>) -> io::Result<BTreeMap<String, String>> {
    Ok(parse(&as_text(all)?))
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
    use super::{may_be_said, parse, said};

    #[test]
    fn a_line_that_is_no_setting_is_said_by_its_number() {
        let text = "\u{feff}A=1\nKEY=\"one\ntwo\"\n\npostgres://admin:hunter5@db/app?sslmode=require\r\n# no\nnothing\nhUnter7Zz==\nhUnter8Zz=\nLAST=\n";
        let vars = parse(text);
        let all = vars.iter().map(|(k, v)| (k.as_str(), v.as_str()));
        let words = said(all.clone(), text);
        assert_eq!(
            words,
            "A, KEY, lines 5, 8, 9 and 10 (not shown, they may be secrets)"
        );
        // The file has another text by now.
        let gone = said(all, "A=1\n");
        assert_eq!(gone, "A, KEY, a line (not shown, it may be a secret)");
        assert_eq!(
            said([("x:y", "1")], "x:y=1"),
            "line 1 (not shown, it may be a secret)"
        );
        // Only the one that is asked for, once, and of one that is gone no more than that.
        let of = |name, value, text| said([(name, value)], text);
        assert_eq!(
            of("OLD", "", "OLD=\nB=\n"),
            "line 1 (not shown, it may be a secret)"
        );
        assert_eq!(
            of("B", "k", "A=1\nB= k\n"),
            "line 2 (not shown, it may be a secret)"
        );
        assert_eq!(of("abc", "prod key", ""), super::UNSAID);
        assert_eq!(of("A", "two words", "A=two words"), "A");
    }

    #[test]
    fn which_names_may_be_said() {
        for (name, value) in [
            ("A", "-1"),
            ("_a9", "x"),
            ("apiKey", "/x"),
            ("A", "./x"),
            ("A", "(x)"),
        ] {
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
            ("LAST", ""),
            ("a_b", "\";"),
            ("a_b", "-"),
            ("ab", " x"),
            ("ab", "// prod key"),
            ("ab", "-----END PRIVATE KEY-----"),
            ("ab", "</key>"),
            ("ab", "*prod*"),
            ("ab", "=\\n\","),
            ("ab", "\", \"next\": 1"),
            ("ab", "\nB="),
        ] {
            assert!(!may_be_said(name, value), "{name}={value}");
        }
    }

    /// What stands after a pasted secret.
    const TAILS: [&str; 24] = [
        "",
        "\"",
        "'",
        "`",
        "\";",
        "\",",
        "'),",
        ",",
        ";",
        "\\",
        "\\n\"",
        "\\n\" +",
        "  # the key",
        "\"}",
        "\", \"b\": 1}",
        ":a1",
        " // prod key",
        " (totp)",
        " prod",
        "-----END PRIVATE KEY-----",
        "</key>",
        "*b*",
        "&b=1",
        "|two",
    ];

    /// A pasted secret, wherever its lines end and whatever stands around it: no piece of it is said.
    #[test]
    fn no_piece_of_a_pasted_secret_is_said() {
        const BASE64: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        const BASE64_URL: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        const BASE32: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        const HEADS: [&str; 7] = [
            "",
            "KEY=",
            "KEY=\n",
            "KEY=\"",
            "export KEY='\n",
            "  ",
            "\u{feff}",
        ];
        const ENDS: [&str; 3] = ["\n", "\r\n", "\\\n"];
        // The same ones each time (xorshift).
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut any = move |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state >> 33).unwrap() % below
        };
        for round in 0..30_000 {
            // How many signs go together, and how many of the last ones only fill up.
            let (signs, group, fills) = [
                (BASE64, 4, &[0, 1, 2][..]),
                (BASE64_URL, 4, &[0, 1, 2]),
                (BASE32, 8, &[0, 1, 3, 4, 6]),
            ][round % 3];
            let fill = fills[any(fills.len())];
            let length = group * (1 + any(24)) - fill;
            let sign = |n: usize| char::from(signs.as_bytes()[n]);
            let secret: String = (0..length).map(|_| sign(any(signs.len()))).collect();
            let whole = format!("{secret}{}", "=".repeat(fill));
            let width = [whole.len(), 64, 76, 1 + any(whole.len())][any(4)];
            let lines: Vec<&str> = (0..whole.len())
                .step_by(width)
                .map(|at| &whole[at..whole.len().min(at + width)])
                .collect();
            let (head, tail, end) = (HEADS[any(7)], TAILS[any(TAILS.len())], ENDS[any(3)]);
            let after = ["", "\n", "\nB=\"1\"\n", "\n\nC=\n"][any(4)];
            let text = format!("{head}{}{tail}{after}", lines.join(end));
            let vars = parse(&text);
            let all = vars.iter().map(|(k, v)| (k.as_str(), v.as_str()));
            let mut texts = vec![text.as_str()];
            // A word after a space cannot be told from a value once the line is gone.
            if ![" prod", " (totp)"].contains(&tail) {
                texts.push("");
            }
            for now in texts {
                let words = said(all.clone(), now);
                let piece = (0..(length + 1).saturating_sub(6))
                    .map(|at| &secret[at..at + 6])
                    .find(|p| words.contains(p));
                assert_eq!(piece, None, "{text:?} is said as {words:?}");
            }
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
