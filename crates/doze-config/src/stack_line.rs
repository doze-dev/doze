//! The `stack = "…"` line in the text of a doze.hcl, written and taken out again. Nothing else of the text changes: not a
//! comment, not a blank line, not how the file ends its lines.

use doze_hcl::syntax::{Source, parse_body};
use hcl_edit::Span as _;
use hcl_edit::expr::Expression;
use hcl_edit::structure::{Body, Structure};

/// Beside a line that was not there before: who reads the file later leaves it.
const WHY: &str = "# the name its containers keep their data under";

/// The text with the line in it, and what takes it out again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub text: String,
    /// What `stack` was before, as it stood in the file (`"bob's app"`); `None`: there was no such line.
    pub before: Option<String>,
    /// All that was put in where there was no such line.
    pub added: Option<String>,
}

/// The text as it was before, and the name that it gives the stack; empty: none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undone {
    pub text: String,
    pub name: String,
}

/// Why the name cannot be written: a person has to do it, and how depends on this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum No {
    /// `stack = env("X")`: X says it.
    Env(String),
    /// It is made of something else.
    Made,
    /// The file cannot be changed.
    File(String),
}

impl std::fmt::Display for No {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            No::Env(var) => write!(f, "its `stack` is what the variable {var} says"),
            No::Made => f.write_str("its `stack` is not a name in quotes: it is worked out"),
            No::File(why) => f.write_str(why),
        }
    }
}

/// `text` with the stack called `name`.
///
/// # Errors
/// Why the line cannot be written there.
pub fn write(text: &str, name: &str) -> Result<Written, No> {
    let body = parsed(text)?;
    let (new, before, added) = match value(&body)? {
        Some((at, _)) => {
            let old = text.get(at.clone()).unwrap_or_default().to_owned();
            (spliced(text, at, &quoted(name)), Some(old), None)
        }
        None => {
            let ends = if text.contains("\r\n") { "\r\n" } else { "\n" };
            let at = place(text, &body);
            let cut = at > mark(text) && !text.get(..at).is_some_and(|t| t.ends_with('\n'));
            let lead = if cut { ends } else { "" };
            // Alone between what is above and the first block, as a person writes it.
            let next = text.get(at..).unwrap_or_default();
            let gap = match next.lines().next() {
                Some(l) if !l.trim().is_empty() => ends,
                _ => "",
            };
            let added = format!("{lead}{} {WHY}{ends}{gap}", line(name));
            (spliced(text, at..at, &added), None, Some(added))
        }
    };
    checked(&new, name)?;
    Ok(Written {
        text: new,
        before,
        added,
    })
}

/// `text`, in which [`write()`] wrote `name`, with what was there `before`, or without what was `added`; `None`: it says
/// another name by now, or none, and that is a person's.
///
/// # Errors
/// Why it cannot be changed.
pub fn undo(
    text: &str,
    name: &str,
    (before, added): (Option<&str>, Option<&str>),
) -> Result<Option<Undone>, No> {
    let body = parsed(text)?;
    let at = match value(&body) {
        Ok(Some((at, now))) if now == name => at,
        _ => return Ok(None),
    };
    let new = match (before, added.and_then(|a| text.split_once(a))) {
        (Some(before), _) => spliced(text, at, before),
        (None, Some((above, below))) => format!("{above}{below}"),
        (None, None) => without(text, at),
    };
    let now = value(&parsed(&new)?)?;
    if now.is_some() != before.is_some() {
        return Err(astray());
    }
    Ok(Some(Undone {
        text: new,
        name: now.map(|(_, name)| name).unwrap_or_default(),
    }))
}

/// `text` without the line whose value is `at`, which a person changed around it: a comment of theirs beside it stays.
fn without(text: &str, at: std::ops::Range<usize>) -> String {
    let start = text
        .get(..at.start)
        .and_then(|t| t.rfind('\n'))
        .map_or(mark(text), |i| i + 1);
    let rest = text.get(at.end..).unwrap_or_default();
    let end = rest.find('\n').map_or(text.len(), |i| at.end + i + 1);
    let above = text.get(..start).unwrap_or_default();
    let below = text.get(end..).unwrap_or_default();
    match text.get(at.end..end).unwrap_or_default().trim() {
        "" | WHY => format!("{above}{below}"),
        said => {
            let ends = if rest.contains("\r\n") { "\r\n" } else { "\n" };
            format!("{above}{said}{ends}{below}")
        }
    }
}

/// The line that calls the stack `name`.
#[must_use]
pub fn line(name: &str) -> String {
    format!("stack = {}", quoted(name))
}

fn parsed(text: &str) -> Result<Body, No> {
    parse_body(&Source::new(text)).map_err(|_| No::File("it does not read".to_owned()))
}

/// Where the value of `stack` is, and what it says.
fn value(body: &Body) -> Result<Option<(std::ops::Range<usize>, String)>, No> {
    let all = body.iter().filter_map(Structure::as_attribute);
    let Some(attr) = all.into_iter().find(|a| a.key.as_str() == "stack") else {
        return Ok(None);
    };
    match (&attr.value, attr.value.span()) {
        (Expression::String(s), Some(at)) => Ok(Some((at, s.value().to_string()))),
        (made, _) => Err(read_by(made).map_or(No::Made, No::Env)),
    }
}

/// The variable that says it, when it is `env("X")` and no more than a default beside.
fn read_by(made: &Expression) -> Option<String> {
    let Expression::FuncCall(f) = made else {
        return None;
    };
    let named = f.name.namespace.is_empty() && f.name.name.as_str() == "env";
    match f.args.iter().next().filter(|_| named)? {
        Expression::String(var) => Some(var.value().to_string()),
        _ => None,
    }
}

/// Where a line of its own goes: after the arguments that the file starts with, or before the first block, under what the
/// file says of itself.
fn place(text: &str, body: &Body) -> usize {
    let after = |byte: usize| {
        let rest = text.get(byte..).and_then(|t| t.find('\n'));
        rest.map_or(text.len(), |i| byte + i + 1)
    };
    let first = body.iter().take_while(|s| s.is_attribute()).last();
    if let Some(end) = first.and_then(|s| s.span()).map(|s| s.end) {
        return after(end);
    }
    let mark = mark(text);
    let mut at = mark;
    // Comments with a blank line under them are the file's; without one they are the first block's.
    for line in text.get(mark..).unwrap_or_default().split_inclusive('\n') {
        match line.trim() {
            "" if at > mark => return at + line.len(),
            said if said.starts_with('#') || said.starts_with("//") => at += line.len(),
            _ => break,
        }
    }
    mark
}

/// Where the text begins, after the mark that some editors put first.
fn mark(text: &str) -> usize {
    text.len() - text.trim_start_matches('\u{feff}').len()
}

/// `name` as doze.hcl has a text. What cannot be written so does not say `name` then, and is not kept ([`checked`]).
fn quoted(name: &str) -> String {
    let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
    let escaped = escaped.replace("${", "$${").replace("%{", "%%{");
    format!("\"{escaped}\"")
}

fn spliced(text: &str, at: std::ops::Range<usize>, with: &str) -> String {
    let above = text.get(..at.start).unwrap_or_default();
    let below = text.get(at.end..).unwrap_or_default();
    format!("{above}{with}{below}")
}

/// `text` reads and says `name`: a file that a person wrote is not left with less in it than it had.
fn checked(text: &str, name: &str) -> Result<(), No> {
    match value(&parsed(text)?)? {
        Some((_, now)) if now == name => Ok(()),
        _ => Err(astray()),
    }
}

fn astray() -> No {
    No::File("the line would not say what it should there".to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const LINE: &str = "stack = \"shop\" # the name its containers keep their data under\n";

    /// The text as it was before `w` was written with `name`.
    fn back(w: &Written, name: &str) -> String {
        let how = (w.before.as_deref(), w.added.as_deref());
        undo(&w.text, name, how).unwrap().unwrap().text
    }

    /// Each with where the line goes; and taken out again the file is what it was.
    #[test]
    fn the_line_goes_in_and_out_and_nothing_else_changes() {
        let app = "app \"web\" {\n  run = \"x\" # mine\n}\n";
        let cases = [
            (app.to_owned(), format!("{LINE}\n{app}")),
            // The comment is the block's.
            (format!("# web\n{app}"), format!("{LINE}\n# web\n{app}")),
            // The file's own.
            (
                format!("# doze.hcl\n# ours\n\n{app}"),
                format!("# doze.hcl\n# ours\n\n{LINE}\n{app}"),
            ),
            (
                format!("doze = \">= 0.2\" # the oldest\n\n{app}"),
                format!("doze = \">= 0.2\" # the oldest\n{LINE}\n{app}"),
            ),
            (format!("\u{feff}{app}"), format!("\u{feff}{LINE}\n{app}")),
            (String::new(), LINE.to_owned()),
        ];
        for (text, want) in cases {
            for (text, want) in [
                (text.clone(), want.clone()),
                (text.replace('\n', "\r\n"), want.replace('\n', "\r\n")),
            ] {
                let w = write(&text, "shop").unwrap();
                if !text.is_empty() {
                    assert_eq!(w.text, want, "{text:?}");
                }
                assert_eq!(w.before, None);
                assert_eq!(back(&w, "shop"), text);
            }
        }
        // A block right under what the file starts with, and a file that ends without ending its line.
        for text in ["home = \"/h\"\napp \"web\" {}\n", "home = \"/h\""] {
            let w = write(text, "shop").unwrap();
            assert!(w.text.starts_with("home = \"/h\"\nstack = \"shop\""));
            assert_eq!(back(&w, "shop"), text);
        }
    }

    #[test]
    fn a_name_that_is_there_is_changed_in_its_place() {
        let text = "home  = \"/h\"\nstack = \"guests\" // ours\n\napp \"web\" {}\n";
        let w = write(text, "visits").unwrap();
        assert_eq!(w.text, text.replace("guests", "visits"));
        assert_eq!(w.before.as_deref(), Some("\"guests\""));
        assert_eq!(back(&w, "visits"), text);
    }

    /// A name is any text, there and back as it stood in the file.
    #[test]
    fn a_name_that_is_no_plain_word_goes_and_comes_back() {
        for old in ["\"bob's app\"", r#""a \"b\" \u0063""#, r#""$${x}""#] {
            let text = format!("stack = {old} # ours\n");
            for name in ["shop", "bob's app", r#"a "b" \c"#, "${x} %{y}"] {
                let w = write(&text, name).unwrap();
                assert_eq!(back(&w, name), text, "{name}");
            }
        }
        assert!(write("", "a\nb").is_err());
    }

    #[test]
    fn what_a_person_wrote_since_is_theirs() {
        for text in ["stack = \"other\"\n", "app \"web\" {}\n", "stack = var.x\n"] {
            assert_eq!(undo(text, "shop", (None, None)), Ok(None), "{text}");
        }
        let kept = undo(
            "stack = \"shop\" # ours\napp \"w\" {}\n",
            "shop",
            (None, Some("x")),
        );
        assert_eq!(kept.unwrap().unwrap().text, "# ours\napp \"w\" {}\n");
    }

    #[test]
    fn what_cannot_be_changed_is_said() {
        for (text, why) in [
            ("stack = var.name\n", No::Made),
            ("stack = \"a-${var.b}\"\n", No::Made),
            ("stack = upper(env(\"X\"))\n", No::Made),
            ("stack = env(\"X\", \"shop\")\n", No::Env("X".into())),
            ("app \"web\" {\n", No::File("it does not read".into())),
        ] {
            assert_eq!(write(text, "shop"), Err(why), "{text}");
        }
    }
}
