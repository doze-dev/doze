//! What is said of a part, naming the container by its image, as the person does. None has a password
//! in it: what a command said is cleaned of it first ([`last_words`]).

use super::inside::Ended;
use doze_engine::stack::Shown;
use std::time::Duration;

/// How much of what a command said is kept: its last lines, and at most this many letters.
const LINES: usize = 5;
const LETTERS: usize = 600;

/// What a command is run for, for the sentence when it fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum For {
    Setup,
    Remove,
}

/// A part.
#[derive(Debug, Clone, Copy)]
pub(super) struct Of<'a> {
    pub image: &'a str,
    pub stack: &'a str,
}

/// Why a command that ended so did not do its work; `said` is cleaned.
pub(super) fn failed(of: Of<'_>, what: For, ended: &Ended, said: &str, limit: Duration) -> String {
    let Of { image, stack } = of;
    let (started, word) = match what {
        For::Setup => (
            format!("the shared {image} could not be made ready for {stack}"),
            "setup",
        ),
        For::Remove => (
            format!("{stack}'s data in the shared {image} was not removed"),
            "remove",
        ),
    };
    let how = match ended {
        Ended::Code { code, .. } => format!("its {word} ended with code {code}"),
        Ended::Late { .. } => format!("its {word} did not end within {}s", limit.as_secs()),
        Ended::Cut(why) => return format!("{started}: its {word} did not run to its end: {why}"),
    };
    let said = if said.is_empty() {
        String::new()
    } else {
        format!(": {said}")
    };
    format!("{started}: {how}{said}")
}

/// There is nothing of `stack`'s to reset.
pub(super) fn nothing(image: &str, stack: &str) -> String {
    format!("{stack} has nothing in the shared {image}")
}

/// The recipe does not say how to delete one stack's data.
pub(super) fn no_remove(image: &str) -> String {
    format!("doze cannot delete one project's data in the shared {image}, only all of it")
}

/// Nobody has a part of it.
pub(super) fn unused(image: &str) -> String {
    format!("no project uses a shared {image}")
}

/// It was taken out of the run.
pub(super) fn off(image: &str) -> String {
    format!("the shared {image} is off; `doze containers on {image}` turns it on")
}

/// The daemon could not take it in.
pub(super) fn not_here(image: &str, why: &str) -> String {
    format!("the shared {image} is not available: {why}")
}

/// Its port is another program's; `holder` is who, when that is known.
pub(super) fn port_taken(port: u16, holder: Option<&str>) -> String {
    let holder = holder.unwrap_or("another program");
    format!(
        "its port {port} on 127.0.0.1 is held by {holder}. Its projects' apps look for it there, so doze gives it no other: \
         it comes back once the port is free"
    )
}

/// The end of what a command said, on one line, without `password` and without what `shown` hides.
pub(super) fn last_words(said: &str, password: &str, shown: &Shown) -> String {
    // The password goes first: what cuts and joins the text afterwards must not leave half of it.
    let hidden = shown.text(said.replace(password, "***"));
    let plain = plain(&hidden);
    let lines: Vec<&str> = plain
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let last = lines
        .get(lines.len().saturating_sub(LINES)..)
        .unwrap_or_default();
    let text = last.join("; ");
    let over = text.chars().count().saturating_sub(LETTERS);
    let text = if over > 0 {
        format!("…{}", text.chars().skip(over).collect::<String>())
    } else {
        text
    };
    // The sentence it stands in has its own.
    text.trim_end_matches('.').to_owned()
}

/// `text` without what moves a terminal's cursor or colours it, and without other control characters.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => {
                if chars.next_if_eq(&'[').is_some() {
                    while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
                }
            }
            '\n' | '\r' => out.push('\n'),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const OF: Of<'_> = Of {
        image: "db:1",
        stack: "shop",
    };

    #[test]
    fn the_last_words_are_short_plain_and_without_the_password() {
        let said = "one\ntwo\n\u{1b}[31mthree\u{1b}[0m pa55word\nfour\r\n\nfive\x07!\nsix pa55wordpa55word.\n";
        let words = last_words(said, "pa55word", &Shown::default());
        assert_eq!(words, "two; three ***; four; five !; six ******");
        let long = format!("{}pa55word", "x".repeat(5000));
        let words = last_words(&long, "pa55word", &Shown::default());
        assert!(words.ends_with("xxx***") && words.chars().count() == LETTERS + 1);
        assert_eq!(last_words("", "p", &Shown::default()), "");
    }

    #[test]
    fn a_failure_says_what_and_how() {
        let limit = Duration::from_secs(60);
        let code = Ended::Code {
            code: 3,
            said: String::new(),
        };
        assert_eq!(
            failed(OF, For::Setup, &code, "no such role", limit),
            "the shared db:1 could not be made ready for shop: its setup ended with code 3: no such role"
        );
        let late = Ended::Late {
            said: String::new(),
        };
        assert_eq!(
            failed(OF, For::Remove, &late, "", limit),
            "shop's data in the shared db:1 was not removed: its remove did not end within 60s"
        );
        assert_eq!(
            failed(
                OF,
                For::Setup,
                &Ended::Cut("it was cut off".into()),
                "",
                limit
            ),
            "the shared db:1 could not be made ready for shop: its setup did not run to its end: it was cut off"
        );
    }
}
