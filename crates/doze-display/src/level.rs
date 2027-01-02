//! A log line's severity, read from what the program wrote. Programs print what they like, so this is a reading of
//! the common shapes and not a promise: a level word near the front (`[warn]`, `ERROR:`, `| info |`, the `LOG:`
//! postgres puts after its prefix), logfmt (`level=warn`, `lvl=`, `severity=`), and what JSON loggers write
//! (`{"level":"error"}`, `"severity":"WARNING"`, and pino's numbers, 30 for info).

use crate::gonum::lower;

/// A log line's level, least severe first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogLevel {
    /// Debug and trace.
    Debug,
    /// Info, notice, and a line that says nothing.
    Info,
    /// Warnings.
    Warn,
    /// Errors, panics and fatals.
    Error,
}

impl LogLevel {
    /// Every level, least severe first.
    pub const ALL: [Self; 4] = [Self::Debug, Self::Info, Self::Warn, Self::Error];

    /// The level's word: `debug`, `info`, `warn`, `error`.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }

    /// Its three-letter tag: `DBG`, `INF`, `WRN`, `ERR`.
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            Self::Debug => "DBG",
            Self::Info => "INF",
            Self::Warn => "WRN",
            Self::Error => "ERR",
        }
    }

    /// A logs filter that shows this level and up, as the filter reads it. (Go: `LevelNames`.)
    #[must_use]
    pub fn filter_name(self) -> &'static str {
        match self {
            Self::Debug => "debug and up",
            Self::Info => "info and up",
            Self::Warn => "warnings and up",
            Self::Error => "errors only",
        }
    }
}

/// The words a level is written as, in the order they are looked for.
const WORDS: [(&str, LogLevel); 16] = [
    ("fatal", LogLevel::Error),
    ("panic", LogLevel::Error),
    ("critical", LogLevel::Error),
    ("error", LogLevel::Error),
    ("err", LogLevel::Error),
    ("warning", LogLevel::Warn),
    ("warn", LogLevel::Warn),
    ("wrn", LogLevel::Warn),
    ("info", LogLevel::Info),
    ("inf", LogLevel::Info),
    ("notice", LogLevel::Info),
    ("log", LogLevel::Info),
    ("debug", LogLevel::Debug),
    ("dbg", LogLevel::Debug),
    ("trace", LogLevel::Debug),
    ("trc", LogLevel::Debug),
];

// fuzz:parser fuzz_level
/// The level a line says, or `None` for a line that says nothing. (Go: `Level`.)
#[must_use]
pub fn level(line: &str) -> Option<LogLevel> {
    // The first 120 bytes of the line lowered, as Go lowers the whole line and then cuts it: on the stack, since
    // this runs for every line a logs view draws.
    let mut buf = [0_u8; HEAD + 4];
    let mut n = 0;
    for c in line.chars() {
        if n >= HEAD {
            break;
        }
        let l = lower(c);
        if let Some(slot) = buf.get_mut(n..n + l.len_utf8()) {
            l.encode_utf8(slot);
        }
        n += l.len_utf8();
    }
    let head = buf.get(..n.min(HEAD)).unwrap_or_default();
    let keyed = if has_key(head) { keyed(head) } else { None };
    keyed.or_else(|| near_front(head.get(..60).unwrap_or(head)))
}

const HEAD: usize = 120;

/// Whether a level's key may be in `head`: one walk that stops most lines before [`keyed`] looks for each key in turn.
fn has_key(head: &[u8]) -> bool {
    head.iter().enumerate().any(|(at, &b)| {
        let ends_a_key = b == b'=' || b == b'"' && head.get(at + 1) == Some(&b':');
        ends_a_key
            && head.get(..at).is_some_and(|before| {
                // "loglevel" ends in "level".
                [b"level".as_slice(), b"lvl", b"severity"]
                    .iter()
                    .any(|key| before.ends_with(key))
            })
    })
}

/// A level under a key, wherever it falls: JSON (`"level":`) or logfmt (`level=`).
fn keyed(head: &[u8]) -> Option<LogLevel> {
    for key in ["level", "lvl", "severity", "loglevel"] {
        let key = key.as_bytes();
        for pre in [
            [b"\"", key, b"\":"].as_slice(),
            &[b"\"", key, b"\": "],
            &[key, b"="],
        ] {
            let Some(at) = find(head, pre) else {
                continue;
            };
            let rest = head
                .get(at + pre.iter().map(|p| p.len()).sum::<usize>()..)
                .unwrap_or_default();
            let start = rest
                .iter()
                .position(|&b| b != b'"' && b != b' ')
                .unwrap_or(rest.len());
            let val = rest.get(start..).unwrap_or_default();
            let end = val
                .iter()
                .position(|b| b"\", }".contains(b))
                .unwrap_or(val.len());
            if let Some(l) = value_level(val.get(..end).unwrap_or_default()) {
                return Some(l);
            }
        }
    }
    None
}

/// A level word near the front: `[warn]`, ` warn `, `|warn|`, ` warn:`, or leading the line. Of several, the one that
/// comes first in [`WORDS`], not in the line. It walks the line once, from word to word, since a logs filter asks this
/// of every line kept: looking for each word at each place took 13 to 20 µs a line, this takes under one.
fn near_front(head: &[u8]) -> Option<LogLevel> {
    let mut best = WORDS.len();
    // The byte before `rest`; none at the line's start.
    let mut before = None;
    let mut rest = head;
    while let Some(&next) = rest.first() {
        let letters = rest.iter().take_while(|b| b.is_ascii_lowercase()).count();
        let Some((word, after)) = rest.split_at_checked(letters.max(1)) else {
            break;
        };
        if let Some(&close) = after.first()
            && letters > 0
            && stands_alone(before, close)
        {
            best = WORDS
                .iter()
                .take(best)
                .position(|(w, _)| w.as_bytes() == word)
                .unwrap_or(best);
        }
        before = Some(word.last().copied().unwrap_or(next));
        rest = after;
    }
    WORDS.get(best).map(|&(_, level)| level)
}

/// Whether what is around a word sets it apart as a level: brackets, bars, spaces, or a colon after it.
fn stands_alone(before: Option<u8>, after: u8) -> bool {
    matches!(
        (before, after),
        (Some(b'['), b']') | (Some(b'|'), b'|') | (Some(b' ') | None, b' ' | b':')
    )
}

/// A value found under a level key: a word, or pino's numbers.
fn value_level(v: &[u8]) -> Option<LogLevel> {
    match v {
        b"10" | b"20" => Some(LogLevel::Debug),
        b"30" => Some(LogLevel::Info),
        b"40" => Some(LogLevel::Warn),
        b"50" | b"60" => Some(LogLevel::Error),
        _ => WORDS
            .iter()
            .find(|(w, _)| w.as_bytes() == v)
            .map(|&(_, l)| l),
    }
}

/// Where `parts`, one after another, first occur in `hay`.
fn find(hay: &[u8], parts: &[&[u8]]) -> Option<usize> {
    let len: usize = parts.iter().map(|p| p.len()).sum();
    (0..=hay.len().checked_sub(len)?)
        .find(|&i| starts_with(hay.get(i..).unwrap_or_default(), parts))
}

fn starts_with(mut s: &[u8], parts: &[&[u8]]) -> bool {
    for part in parts {
        match s.strip_prefix(*part) {
            Some(rest) => s = rest,
            None => return false,
        }
    }
    true
}

/// A line's level for a logs filter, and its tag: a line that says nothing counts as info, with no tag, so it is
/// shown by default and hidden by "warnings and up". (Go: `Rank`.)
#[must_use]
pub fn rank(line: &str) -> (LogLevel, Option<&'static str>) {
    match level(line) {
        Some(l) => (l, Some(l.tag())),
        None => (LogLevel::Info, None),
    }
}

#[cfg(test)]
mod by_pattern;

#[cfg(test)]
mod tests {
    use super::{LogLevel, by_pattern, level};

    // Go: TestLevel. Level reads the shapes programs commonly log in, and says nothing about a line that does not
    // carry one, so a logs view can tell "info" from "unknown".
    #[test]
    fn level_reads_common_shapes() {
        use LogLevel::{Debug, Error, Info, Warn};
        for (line, want) in [
            ("INF listening addr=:8080", Some(Info)),
            ("[error] upstream timed out", Some(Error)),
            ("ERROR: relation \"x\" does not exist", Some(Error)),
            (
                "2026-10-11 14:04:00.123 UTC [612] LOG:  checkpoint complete",
                Some(Info),
            ),
            (
                "2026-10-11 14:04:00.123 UTC [612] WARNING:  too many",
                Some(Warn),
            ),
            ("level=warn msg=\"slow\" ms=212", Some(Warn)),
            ("ts=1 lvl=debug msg=x", Some(Debug)),
            (r#"{"level":"error","msg":"boom"}"#, Some(Error)),
            (r#"{"time":1,"msg":"x","level": "INFO"}"#, Some(Info)),
            (r#"{"severity":"WARNING","message":"x"}"#, Some(Warn)),
            (r#"{"level":50,"msg":"pino error"}"#, Some(Error)),
            (r#"{"level":30,"msg":"pino info"}"#, Some(Info)),
            ("GET /products 200 12ms", None),
            ("listening on :3000", None),
            ("", None),
        ] {
            assert_eq!(level(line), want, "level({line:?})");
        }
    }

    /// One walk over the line says what looking for every pattern says.
    fn same(line: &str) {
        assert_eq!(
            level(line).map(LogLevel::word),
            by_pattern::level(line),
            "level({line:?})"
        );
    }

    /// Lines as programs print them: databases, proxies, brokers, loggers of several languages, stack traces.
    const PRINTED: &[&str] = &[
        "2026-10-11 14:04:00.123 UTC [1] LOG:  starting PostgreSQL 18.1 on aarch64-unknown-linux-musl",
        "2026-10-11 14:04:00.123 UTC [77] FATAL:  password authentication failed for user \"app\"",
        "2026-10-11 14:04:00.123 UTC [77] STATEMENT:  select log from error where level = 'warn'",
        "1:M 11 Oct 2026 14:04:00.123 * Ready to accept connections tcp",
        "1:M 11 Oct 2026 14:04:00.123 # Warning: no config file specified, using the default config",
        "2026/10/11 14:04:00 [error] 29#29: *1 connect() failed (111: Connection refused)",
        "2026/10/11 14:04:00 [notice] 1#1: start worker process 30",
        "10.0.0.1 - - [11/Oct/2026:14:04:00 +0000] \"GET /error?level=warn HTTP/1.1\" 200 612",
        "[2026-10-11 14:04:00,123] INFO [KafkaServer id=1] started (kafka.server.KafkaServer)",
        "[2026-10-11 14:04:00,123] WARN [Consumer clientId=a] Error while fetching metadata",
        "2026-10-11T14:04:00.123+02:00  INFO 1 --- [           main] com.example.App : Started App",
        "2026-10-11T14:04:00.123+02:00 ERROR 1 --- [nio-8080-exec-1] o.a.c.c.C.[.[.[/] : Servlet.service()",
        "WARNING:root:disk nearly full",
        "INFO:     127.0.0.1:53210 - \"GET / HTTP/1.1\" 200 OK",
        "2026-10-11 14:04:00,123 - app.worker - CRITICAL - out of memory",
        "{\"level\":30,\"time\":1791727440123,\"pid\":7,\"hostname\":\"a\",\"msg\":\"listening\"}",
        "{\"@timestamp\":\"2026-10-11T14:04:00Z\",\"loglevel\":\"ERROR\",\"message\":\"boom\"}",
        "{\"time\":\"2026-10-11T14:04:00Z\",\"level\":\"verbose\",\"lvl\": \"warn\",\"msg\":\"x\"}",
        "time=2026-10-11T14:04:00.123Z level=INFO msg=\"server started\" addr=:8080",
        "time=\"2026-10-11T14:04:00Z\" level=warning msg=\"deprecated flag\"",
        "ts=2026-10-11T14:04:00Z caller=main.go:1 loglevel=debug msg=x",
        "\u{1b}[2m2026-10-11T14:04:00Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m app: ready",
        "2026-10-11T14:04:00.123456Z  WARN hyper::proto: connection error: broken pipe",
        "I1011 14:04:00.123456       1 server.go:150] Starting",
        "|INFO| epoch 1 |warn| retry",
        "GET /products 200 12ms",
        "  at Object.<anonymous> (/app/error.js:10:5)",
        "panic: runtime error: index out of range [5] with length 3",
        "thread 'main' panicked at src/main.rs:3:5:",
        "Traceback (most recent call last):",
        "✓ Compiled /log in 1.2s",
        "ERROR",
        "error:",
        " info",
        "severity=",
        "level=\"",
        "\"level\":",
    ];

    #[test]
    fn one_walk_reads_printed_lines_as_every_pattern_does() {
        for line in PRINTED {
            same(line);
            same(&line.to_uppercase());
            // Cut anywhere, and pushed along to where the reading of the front ends.
            for (at, _) in line.char_indices() {
                same(&line[..at]);
                same(&line[at..]);
            }
            for n in [1, 30, 50, 55, 59, 60, 61, 100, 110, 119, 120, 121] {
                same(&format!("{}{line}", "x".repeat(n)));
                same(&format!("{}{line}", "é ".repeat(n / 2)));
            }
        }
        same(&"error ".repeat(20_000));
        same(&format!("{} error ", "漢".repeat(50_000)));
    }

    #[test]
    fn one_walk_reads_lines_of_random_parts_as_every_pattern_does() {
        const PARTS: &[&str] = &[
            "fatal",
            "panic",
            "critical",
            "error",
            "err",
            "warning",
            "warn",
            "wrn",
            "info",
            "inf",
            "notice",
            "log",
            "debug",
            "dbg",
            "trace",
            "trc",
            "ERROR",
            "Warn",
            "İNFO",
            "ınfo",
            "K",
            "level",
            "lvl",
            "severity",
            "loglevel",
            "\"",
            "\":",
            "\": ",
            "=",
            ":",
            " ",
            " ",
            "[",
            "]",
            "|",
            "{",
            "}",
            ",",
            "10",
            "30",
            "50",
            "x",
            "é",
            "漢",
            "ß",
            "\t",
            "\u{1b}[31m",
            "lorem ipsum dolor ",
        ];
        let mut x = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |below: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            usize::try_from(x % below as u64).unwrap_or(0)
        };
        let lines = std::env::var("DOZE_LEVEL_LINES").map_or(20_000, |n| n.parse().unwrap());
        for _ in 0..lines {
            let line: String = (0..next(24)).map(|_| PARTS[next(PARTS.len())]).collect();
            same(&line);
        }
    }
}
