//! A container's log in the live view: the line above it, its keys, and a line of output made safe to draw.
//! `container.logs` reads the kept log and wakes nothing, so a sleeping or stopped container's log opens like any
//! other; following one that sleeps waits for it, and says so.

use crate::container;
use crate::format::count;
use crate::invocation::Invocation;
use crate::text::Line;
use crate::top::Key;
use doze_containers_proto::control::{ContainerPhase, ContainerView};

/// How many lines the live view keeps of one log.
pub const KEPT: usize = 2000;

/// `2,000`: a count with its thousands apart.
#[must_use]
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// ` dzc › shop-api-1 › logs`: where the person is, from the program down.
#[must_use]
pub fn crumbs(inv: &Invocation, steps: &[&str]) -> Line {
    let mut text = format!(" {}", inv.program());
    for s in steps {
        text.push_str(" › ");
        text.push_str(s);
    }
    Line::of(text)
}

/// What is shown of a log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Showing {
    /// New lines are followed as they come.
    pub following: bool,
    /// The stream is open (it ends when the container sleeps or exits).
    pub open: bool,
    /// Lines kept.
    pub kept: usize,
    /// With a search: how many of them it leaves.
    pub found: Option<usize>,
}

/// The right of the log's first line: the container's state, whether new lines are followed, how much is kept.
/// `● awake · following · 2,000 lines kept`; following a container that sleeps: `· asleep · new lines appear when
/// it wakes`; with a search, `12 of 2,000 lines`.
#[must_use]
pub fn state(c: &ContainerView, s: &Showing) -> Line {
    let mark = container::mark(c);
    let word = match (c.phase, c.exit_code) {
        (ContainerPhase::Exited, Some(code)) => format!("exited ({code})"),
        _ => container::state_word(c.phase).to_owned(),
    };
    let l = Line::new().span(mark.tone, format!("{} {word}", mark.glyph));
    let kept = match s.found {
        Some(n) => format!("{} of {}", thousands(n), count_lines(s.kept)),
        None => format!("{} kept", count_lines(s.kept)),
    };
    let follow = match (s.following, s.open, c.phase) {
        (true, false, ContainerPhase::Asleep) => "new lines appear when it wakes",
        (true, false, ContainerPhase::Exited | ContainerPhase::Created) => "it is not running",
        (true, _, _) => "following",
        (false, _, _) => "not following",
    };
    l.text(format!(" · {follow} · {kept}"))
}

fn count_lines(n: usize) -> String {
    count(n, "line", "lines").replacen(&n.to_string(), &thousands(n), 1)
}

/// The log's keys.
#[must_use]
pub fn legend(following: bool, wrapped: bool) -> Vec<Key> {
    let key = |key, does: &str| Key {
        key,
        does: does.to_owned(),
    };
    vec![
        key("f", if following { "follow off" } else { "follow on" }),
        key("/", "search"),
        key("w", if wrapped { "wrap off" } else { "wrap" }),
        key("s", "save to file"),
        key("g G", "top bottom"),
        key("esc", "back"),
    ]
}

/// The file a log is saved to, in the folder the program was started in: `shop-api-1.log`.
#[must_use]
pub fn file_name(container: &str) -> String {
    let safe: String = container
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{safe}.log")
}

/// `saved 2,000 lines to shop-api-1.log`.
#[must_use]
pub fn saved(lines: usize, file: &str) -> String {
    format!("saved {} to {file}", count_lines(lines))
}

/// A line of a container's output as it can be drawn: escape sequences (colours, cursor moves) and control
/// characters are taken out, a tab is four spaces. What a program wrote for its own terminal must not move this
/// one's cursor.
#[must_use]
pub fn clean(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.peek() {
                // CSI: parameters, then one final byte.
                Some('[') => {
                    chars.next();
                    for p in chars.by_ref() {
                        if ('@'..='~').contains(&p) {
                            break;
                        }
                    }
                }
                // OSC: to BEL or ESC \.
                Some(']') => {
                    while let Some(p) = chars.next() {
                        if p == '\x07' || (p == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {
                    chars.next();
                }
            },
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::tests::container;

    #[test]
    fn output_is_made_safe_to_draw() {
        assert_eq!(clean("\x1b[31mERROR\x1b[0m upstream\r"), "ERROR upstream");
        assert_eq!(clean("a\tb\x07\x00c"), "a    bc");
        assert_eq!(
            clean("\x1b]0;title\x07shown \x1b]8;;x\x1b\\link"),
            "shown link"
        );
        assert_eq!(clean("cut \x1b[2"), "cut ");
        assert_eq!(clean("\x1bMup ünï"), "up ünï");
    }

    /// Board tui-05's first line and keys.
    #[test]
    fn the_first_line_says_the_state_and_what_is_kept() {
        let inv = Invocation::DZC;
        assert_eq!(
            crumbs(&inv, &["shop-api-1", "logs"]).plain(),
            " dzc › shop-api-1 › logs"
        );
        let mut c = container("shop-api-1", ContainerPhase::Running);
        let mut s = Showing {
            following: true,
            open: true,
            kept: 2000,
            found: None,
        };
        assert_eq!(
            state(&c, &s).plain(),
            "● awake · following · 2,000 lines kept"
        );
        s.found = Some(12);
        s.following = false;
        assert_eq!(
            state(&c, &s).plain(),
            "● awake · not following · 12 of 2,000 lines"
        );
        c.phase = ContainerPhase::Asleep;
        let s = Showing {
            following: true,
            open: false,
            kept: 1,
            found: None,
        };
        assert_eq!(
            state(&c, &s).plain(),
            "· asleep · new lines appear when it wakes · 1 line kept"
        );
        let said: Vec<String> = legend(true, false)
            .iter()
            .map(|k| format!("{} {}", k.key, k.does))
            .collect();
        assert_eq!(
            said,
            [
                "f follow off",
                "/ search",
                "w wrap",
                "s save to file",
                "g G top bottom",
                "esc back"
            ]
        );
        assert_eq!(
            (thousands(999), thousands(1000), thousands(1_234_567)),
            ("999".into(), "1,000".into(), "1,234,567".into())
        );
        assert_eq!(file_name("shop/api 1"), "shop_api_1.log");
        assert_eq!(
            saved(2000, "shop-api-1.log"),
            "saved 2,000 lines to shop-api-1.log"
        );
    }
}
