//! The `stack = "…"` line in the text of a doze.hcl, written and taken out again. Nothing else of the text changes: not a
//! comment, not a blank line, not how the file ends its lines.

use doze_hcl::syntax::{Source, parse_body};
use hcl_edit::Span as _;
use hcl_edit::expr::Expression;
use hcl_edit::structure::{Body, Structure};

/// Beside a line that was not there before: who reads the file later leaves it.
const WHY: &str = "# the name its containers keep their data under";

/// The text with the line in it, and the name it had before; `None`: it had no such line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub text: String,
    pub before: Option<String>,
}

/// `text` with the stack called `name`.
///
/// # Errors
/// Why the line cannot be written there.
pub fn write(text: &str, name: &str) -> Result<Written, String> {
    let body = parsed(text)?;
    let line = format!("stack = {}", quoted(name)?);
    let (new, before) = match value(&body)? {
        Some((at, old)) => {
            let to = quoted(name)?;
            (spliced(text, at, &to), Some(old))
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
            let line = format!("{lead}{line} {WHY}{ends}{gap}");
            (spliced(text, at..at, &line), None)
        }
    };
    checked(new, Some(name)).map(|text| Written { text, before })
}

/// `text`, in which [`write`] wrote `name`, with the name it had `before`; `None`: it says another name by now, or none, and
/// that is a person's.
///
/// # Errors
/// Why it cannot be changed.
pub fn undo(text: &str, name: &str, before: Option<&str>) -> Result<Option<String>, String> {
    let body = parsed(text)?;
    let at = match value(&body) {
        Ok(Some((at, now))) if now == name => at,
        _ => return Ok(None),
    };
    if let Some(before) = before {
        let new = spliced(text, at, &quoted(before)?);
        return checked(new, Some(before)).map(Some);
    }
    let start = text
        .get(..at.start)
        .and_then(|t| t.rfind('\n'))
        .map_or(mark(text), |i| i + 1);
    let rest = text.get(at.end..).unwrap_or_default();
    let end = rest.find('\n').map_or(text.len(), |i| at.end + i + 1);
    let said = text.get(at.end..end).unwrap_or_default().trim();
    // A comment of a person's stays, without the line it stood beside.
    let kept = match said {
        "" | WHY => String::new(),
        said => format!(
            "{said}{}",
            if rest.contains("\r\n") { "\r\n" } else { "\n" }
        ),
    };
    let above = text.get(..start).unwrap_or_default();
    let below = text.get(end..).unwrap_or_default();
    let open = start == mark(text) || above.ends_with("\n\n") || above.ends_with("\r\n\r\n");
    let below = match below
        .strip_prefix("\r\n")
        .or_else(|| below.strip_prefix('\n'))
    {
        Some(rest) if open && kept.is_empty() => rest,
        _ => below,
    };
    checked(format!("{above}{kept}{below}"), None).map(Some)
}

fn parsed(text: &str) -> Result<Body, String> {
    parse_body(&Source::new(text)).map_err(|_| "it does not read".to_owned())
}

/// Where the value of `stack` is, and what it says.
fn value(body: &Body) -> Result<Option<(std::ops::Range<usize>, String)>, String> {
    let all = body.iter().filter_map(Structure::as_attribute);
    let Some(attr) = all.into_iter().find(|a| a.key.as_str() == "stack") else {
        return Ok(None);
    };
    match (&attr.value, attr.value.span()) {
        (Expression::String(s), Some(at)) => Ok(Some((at, s.value().to_string()))),
        _ => Err("its `stack` is not a plain name in quotes".to_owned()),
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

fn quoted(name: &str) -> Result<String, String> {
    let plain = |c: char| c.is_alphanumeric() || " -_.".contains(c);
    match name.chars().all(plain) {
        true => Ok(format!("\"{name}\"")),
        false => Err(format!("{name:?} is not a plain name")),
    }
}

fn spliced(text: &str, at: std::ops::Range<usize>, with: &str) -> String {
    let above = text.get(..at.start).unwrap_or_default();
    let below = text.get(at.end..).unwrap_or_default();
    format!("{above}{with}{below}")
}

/// `text`, if it reads and says `name`: a file that a person wrote is not left with less in it than it had.
fn checked(text: String, name: Option<&str>) -> Result<String, String> {
    match value(&parsed(&text)?)? {
        now if now.as_ref().map(|(_, n)| n.as_str()) == name => Ok(text),
        _ => Err("the line would not say what it should there".to_owned()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const LINE: &str = "stack = \"shop\" # the name its containers keep their data under\n";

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
                let back = undo(&w.text, "shop", None).unwrap();
                assert_eq!(back.as_deref(), Some(text.as_str()));
            }
        }
        // A file that ends without ending its line.
        let w = write("home = \"/h\"", "shop").unwrap();
        assert!(w.text.starts_with("home = \"/h\"\nstack = \"shop\""));
    }

    #[test]
    fn a_name_that_is_there_is_changed_in_its_place() {
        let text = "home  = \"/h\"\nstack = \"guests\" // ours\n\napp \"web\" {}\n";
        let w = write(text, "visits").unwrap();
        assert_eq!(w.text, text.replace("guests", "visits"));
        assert_eq!(w.before.as_deref(), Some("guests"));
        let back = undo(&w.text, "visits", Some("guests")).unwrap();
        assert_eq!(back.as_deref(), Some(text));
    }

    #[test]
    fn what_a_person_wrote_since_is_theirs() {
        for text in ["stack = \"other\"\n", "app \"web\" {}\n", "stack = var.x\n"] {
            assert_eq!(undo(text, "shop", None), Ok(None), "{text}");
        }
        let kept = undo("stack = \"shop\" # ours\napp \"w\" {}\n", "shop", None);
        assert_eq!(kept.unwrap().unwrap(), "# ours\napp \"w\" {}\n");
    }

    #[test]
    fn what_cannot_be_changed_is_said() {
        for text in [
            "stack = var.name\n",
            "stack = \"a-${var.b}\"\n",
            "app \"web\" {\n",
        ] {
            assert!(write(text, "shop").is_err(), "{text}");
        }
    }
}
