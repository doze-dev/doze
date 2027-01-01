//! A container's log in the live view: the line above it, its keys, and a line of output made safe to draw.
//! `container.logs` reads the kept log and wakes nothing, so a sleeping or stopped container's log opens like any
//! other; following one that sleeps waits for it, and says so.

use crate::Container;
use crate::container;
use crate::format::count;
use crate::invocation::Invocation;
use crate::text::Line;
use crate::top::Key;
use doze_containers_proto::control::ContainerPhase;

/// How many lines the live view keeps of one log.
pub const KEPT: usize = 2000;

/// Said when the reading of a log that was open failed: it did not end by itself.
#[must_use]
pub fn broke_off(why: &str) -> String {
    format!("the log broke off here, there may be more of it: {why}")
}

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
pub fn state(c: &Container, s: &Showing) -> Line {
    let mark = container::mark(c);
    let word = crate::ending::state(c);
    let l = Line::new().span(mark.tone, format!("{} {word}", mark.glyph));
    let kept = match s.found {
        Some(n) => format!("{} of {}", thousands(n), count_lines(s.kept)),
        None => format!("{} kept", count_lines(s.kept)),
    };
    let follow = match (s.following, s.open, c.phase) {
        (true, false, ContainerPhase::Asleep) => "new lines appear when it wakes",
        (true, false, ContainerPhase::Exited | ContainerPhase::Created) => "it is not running",
        (true, _, _) => "following",
        (false, _, _) => "paused",
    };
    l.text(format!(" · {follow} · {kept}"))
}

/// In place of [`state`], of a container that is no more: ` removed · these are its last lines · 120 lines kept`.
#[must_use]
pub fn removed(kept: usize) -> Line {
    Line::new().text(format!(
        "removed · its log ends here · {} kept",
        count_lines(kept)
    ))
}

/// Said when the container whose log is open was made anew under its name.
#[must_use]
pub fn made_anew(following: bool) -> &'static str {
    match following {
        true => "it was made anew: this is the new one's log now",
        false => "it was made anew: f reads the new one's log",
    }
}

/// After [`state`], of a container that writes faster than its log can be drawn: ` · 1,204,331 too fast to show`.
#[must_use]
pub fn too_fast(skipped: usize) -> String {
    format!(" · {} too fast to show", thousands(skipped))
}

/// How a log stands that is not followed while lines came all the same, the fullest way to say it first, for the
/// window to take the first that fits: `paused · 12,431 new lines, the first 2,000 kept below`. `below` is how many of
/// the `came` are kept under what is read; with a search, `found` of the `kept` lines are shown.
#[must_use]
pub fn paused(came: usize, below: usize, kept: usize, found: Option<usize>) -> Vec<String> {
    let new = format!("paused · {} new", thousands(came));
    let lines = format!("{new} {}", if came == 1 { "line" } else { "lines" });
    let first = (below < came).then(|| {
        let below = thousands(below);
        format!("{lines}, the first {below} kept below")
    });
    let of = found.map(|n| format!("{new} · {} of {}", thousands(n), count_lines(kept)));
    [of, first, Some(lines), Some(new)]
        .into_iter()
        .flatten()
        .collect()
}

/// Said when a log is followed again after more lines came than are kept: those between are gone from here.
#[must_use]
pub fn caught_up(came: usize) -> String {
    let (came, kept) = (count_lines(came), thousands(KEPT));
    format!("{came} came meanwhile: the newest {kept} are kept, older ones were let go")
}

fn count_lines(n: usize) -> String {
    count(n, "line", "lines").replacen(&n.to_string(), &thousands(n), 1)
}

/// The log's keys.
#[must_use]
pub fn legend(following: bool, wrapped: bool, search: Option<&str>) -> Vec<Key> {
    let key = |key, does: &str| Key {
        key,
        does: does.to_owned(),
    };
    let mut keys = vec![
        key("f", if following { "follow off" } else { "follow on" }),
        key("/", "search"),
        key("w", if wrapped { "wrap off" } else { "wrap" }),
        key("s", "save to file"),
        key("g G", "top bottom"),
        key("esc", search.unwrap_or("back")),
    ];
    if search.is_some() {
        keys.insert(0, key("n N", "match"));
    }
    keys
}

/// Where `n` and `N` stand: `match 3 of 12`, counted from the oldest.
#[must_use]
pub fn match_at(n: usize, of: usize) -> Line {
    Line::of(format!("match {} of {}", thousands(n), thousands(of)))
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

/// A line of a container's log asked for with `timestamps`, taken apart: the time of day it was written in the zone
/// `offset_secs` east of UTC (`17:20:01`), or in UTC marked so (`11:50:01Z`) when the zone is not known, and the
/// line as the container wrote it. The engine puts RFC 3339 in UTC
/// and a space in front (`2026-12-07T17:20:01.535296000Z GET /orders`); a line without that (an engine that does
/// not stamp) is given back whole, with no time.
#[must_use]
pub fn stamped(raw: &str, offset_secs: Option<i32>) -> (Option<String>, &str) {
    let Some((stamp, rest)) = raw.split_once(' ') else {
        return (None, raw);
    };
    let Some(utc) = second_of_day(stamp) else {
        return (None, raw);
    };
    let local = (utc + i64::from(offset_secs.unwrap_or(0))).rem_euclid(86_400);
    let time = format!(
        "{:02}:{:02}:{:02}{}",
        local / 3600,
        local / 60 % 60,
        local % 60,
        if offset_secs.is_some() { "" } else { "Z" }
    );
    (Some(time), rest)
}

/// The engine's stamp in front of `raw`, as it was sent; `None` when there is none. In UTC, so stamps order as text.
#[must_use]
pub fn stamp(raw: &str) -> Option<&str> {
    let (stamp, _) = raw.split_once(' ')?;
    second_of_day(stamp).map(|_| stamp)
}

/// The second of the day in UTC that `stamp` names, when it is one of the engine's.
fn second_of_day(stamp: &str) -> Option<i64> {
    let b = stamp.as_bytes();
    let two = |at: usize| -> Option<i64> {
        let d = stamp.get(at..at + 2)?;
        d.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| d.parse().ok())
            .flatten()
    };
    let shaped = b.len() >= 20
        && b.get(10) == Some(&b'T')
        && b.get(13) == Some(&b':')
        && b.get(16) == Some(&b':')
        && b.last() == Some(&b'Z');
    if !shaped {
        return None;
    }
    let (h, m, sec) = (two(11)?, two(14)?, two(17)?);
    (h < 24 && m < 60 && sec < 61).then_some(h * 3600 + m * 60 + sec.min(59))
}

/// A line of a container's output as it can be drawn: escape sequences (colours, cursor moves) and control
/// characters are taken out, a tab is four spaces. What a program wrote for its own terminal must not move this
/// one's cursor. A line that was written over itself (`10%`, a carriage return, `20%`) is what it was in the end.
#[must_use]
pub fn clean(raw: &str) -> String {
    // The engine's time before the line is not the program's to write over.
    let stamp = raw.len() - stamped(raw, None).1.len();
    let mut again = false;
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
            // What follows is written over the line, when anything does: before a line feed it only ends it.
            '\r' => again = true,
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => {
                if std::mem::take(&mut again) {
                    out.truncate(stamp);
                }
                out.push(c);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::tests::container;

    #[test]
    fn a_stamped_line_gives_its_time_of_day_in_the_persons_zone() {
        let raw = "2026-12-07T11:50:01.535296000Z GET /orders 200 12ms";
        assert_eq!(
            stamped(raw, Some(0)),
            (Some("11:50:01".into()), "GET /orders 200 12ms")
        );
        assert_eq!(
            stamped(raw, Some(19_800)).0.as_deref(),
            Some("17:20:01"),
            "+05:30"
        );
        assert_eq!(
            stamped(raw, Some(-12 * 3600)).0.as_deref(),
            Some("23:50:01"),
            "the day before"
        );
        assert_eq!(
            stamped("2026-12-07T23:59:59Z x", Some(3600)).0.as_deref(),
            Some("00:59:59")
        );
        for bare in [
            "GET /orders 200",
            "no-space-at-all",
            "2026-12-07 11:50:01 a date of its own",
            "2026-12-07T1x:50:01Z x",
            "2026-12-07T25:50:01Z x",
            "",
        ] {
            assert_eq!(stamped(bare, Some(0)), (None, bare), "{bare}");
        }
        assert_eq!(
            stamped("2026-12-07T11:50:01Z ", Some(0)),
            (Some("11:50:01".into()), "")
        );
        assert_eq!(
            stamped(raw, None).0.as_deref(),
            Some("11:50:01Z"),
            "zone not known"
        );
    }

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

    #[test]
    fn a_line_written_over_itself_is_what_it_was_in_the_end() {
        assert_eq!(clean("progress 10%\rprogress 20%\r"), "progress 20%");
        assert_eq!(clean("\rdone\r\r"), "done");
        assert_eq!(
            clean("2026-12-07T11:50:01.535296000Z 10%\r\x1b[2K20%"),
            "2026-12-07T11:50:01.535296000Z 20%"
        );
    }

    #[test]
    fn a_paused_log_says_what_came_and_how_much_of_it_is_there() {
        assert_eq!(
            paused(1, 1, 31, None),
            ["paused · 1 new line", "paused · 1 new"]
        );
        assert_eq!(
            paused(12_431, 2000, 4000, None),
            [
                "paused · 12,431 new lines, the first 2,000 kept below",
                "paused · 12,431 new lines",
                "paused · 12,431 new"
            ]
        );
        assert_eq!(
            paused(3, 3, 2003, Some(12))[0],
            "paused · 3 new · 12 of 2,003 lines"
        );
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
            "● awake · paused · 12 of 2,000 lines"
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
        let said: Vec<String> = legend(true, false, None)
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
