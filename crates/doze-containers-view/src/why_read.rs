//! Reading a stopped container's last log lines for why it stopped: each known cause is a rule over the lines,
//! tried in a fixed order, and the latest line a rule matches wins (a container that keeps restarting writes the same
//! error each time). Only what a line says is taken: a variable's name, a port, a path. Nothing is guessed; a log no
//! rule matches is no cause at all ([`super::why::Cause::Unknown`]).
//!
//! The lines' wording is the images' own: Postgres's and MySQL's/MariaDB's `docker-entrypoint.sh` (docker-library
//! and MariaDB/mariadb-docker), runc's `exec <path>: <error>`, and the shells', Node's, Go's, nginx's, Redis's and
//! Python's ways of saying a port is taken or a variable is missing. `why_tests.rs` holds a sample of each.

/// What a rule found in the lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// A database image's entrypoint refused to start without a password: every variable its message names, in
    /// order (the one to set first, then the image's other ways).
    Password(Vec<String>),
    /// A program asked for a variable that is not set.
    Env(String),
    /// Something already listens on the port it wanted, where it runs.
    PortInUse(Option<u16>),
    /// `exec format error`: the program is for another type of CPU. The path, when the line names it.
    WrongCpu(Option<String>),
    /// Its command, or a program it runs, is not there. `exec`: the engine could not start the command itself.
    NotFound {
        /// The command or path, as the line names it.
        what: Option<String>,
        /// It was the container's own command (`exec <path>: …`, `executable file not found`).
        exec: bool,
    },
    /// It was refused a file or folder. `exec`: its command is not executable.
    Denied {
        /// The path, as the line names it.
        path: Option<String>,
        /// It was the container's own command (`exec <path>: permission denied`).
        exec: bool,
    },
}

/// A rule's find: what it read, and the lines to quote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// What it read.
    pub read: Read,
    /// The lines that show it, as written (trimmed).
    pub quote: Vec<String>,
}

type Rule = fn(&[&str], usize) -> Option<Found>;

/// The rules, in the order they are tried: the most particular first.
const RULES: [Rule; 6] = [password, wrong_cpu, not_found, port_in_use, denied, env];

/// What the lines say of why it stopped; `lines` are the log's text (stamps and escapes already taken off).
#[must_use]
pub fn read(lines: &[&str]) -> Option<Found> {
    RULES
        .iter()
        .find_map(|rule| (0..lines.len()).rev().find_map(|i| rule(lines, i)))
}

/// Words a log uses for its own levels, never a variable's name.
const NOT_NAMES: [&str; 12] = [
    "ERROR", "FATAL", "WARN", "WARNING", "INFO", "DEBUG", "NOTE", "LOG", "HINT", "PANIC", "TCP",
    "UDP",
];

/// A variable's name: capitals, digits and `_`, starting with a capital; three or more long, or with a `_`.
pub(crate) fn is_name(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && word
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && (word.len() >= 3 || word.contains('_'))
        && !NOT_NAMES.contains(&word)
}

/// The variable names in `line`, in order.
fn names(line: &str) -> Vec<String> {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| is_name(w) && w.contains('_'))
        .map(str::to_owned)
        .collect()
}

fn line<'a>(lines: &[&'a str], i: usize) -> &'a str {
    lines.get(i).copied().unwrap_or_default()
}

fn quote(lines: &[&str], at: &[usize]) -> Vec<String> {
    at.iter()
        .map(|i| line(lines, *i).trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Postgres: `Error: Database is uninitialized and superuser password is not specified.` and the lines under it;
/// MySQL and MariaDB: `Database is uninitialized and password option is not specified` and the variables after it.
fn password(lines: &[&str], i: usize) -> Option<Found> {
    let l = line(lines, i).to_ascii_lowercase();
    if !(l.contains("superuser password is not specified")
        || l.contains("password option is not specified"))
    {
        return None;
    }
    // The message goes on in indented lines (and blank ones between): the variables are named there.
    let more = (i + 1..lines.len().min(i + 8))
        .take_while(|j| {
            let next = line(lines, *j);
            next.trim().is_empty() || next.starts_with([' ', '\t', '-'])
        })
        .collect::<Vec<_>>();
    let mut vars: Vec<String> = Vec::new();
    for j in std::iter::once(i).chain(more.iter().copied()) {
        for n in names(line(lines, j)) {
            if !vars.contains(&n) {
                vars.push(n);
            }
        }
    }
    let shown: Vec<usize> = std::iter::once(i)
        .chain(
            more.into_iter()
                .filter(|j| !line(lines, *j).trim().is_empty()),
        )
        .take(3)
        .collect();
    (!vars.is_empty()).then(|| Found {
        read: Read::Password(vars),
        quote: quote(lines, &shown),
    })
}

/// runc's `exec /usr/local/bin/app: exec format error`.
fn wrong_cpu(lines: &[&str], i: usize) -> Option<Found> {
    let l = line(lines, i);
    let at = l.to_ascii_lowercase().find("exec format error")?;
    Some(Found {
        read: Read::WrongCpu(exec_path(l.get(..at).unwrap_or_default())),
        quote: quote(lines, &[i]),
    })
}

/// The path of `exec <path>: ` at the start of what is left of a line.
fn exec_path(head: &str) -> Option<String> {
    let rest = head.trim_end().trim_end_matches(':');
    let path = rest.rsplit_once("exec ").map(|(_, p)| p.trim())?;
    (!path.is_empty() && !path.contains(' ')).then(|| path.trim_matches('"').to_owned())
}

/// The first text in quotes in `s` (`'…'`, `"…"`, `‘…’`).
pub(crate) fn quoted(s: &str) -> Option<String> {
    for (open, close) in [('\'', '\''), ('"', '"'), ('‘', '’')] {
        if let Some((_, rest)) = s.split_once(open)
            && let Some((inside, _)) = rest.split_once(close)
            && !inside.trim().is_empty()
        {
            return Some(inside.to_owned());
        }
    }
    None
}

/// The word just before `: <tail>` in `l` (`sh: 1: foo: not found` gives `foo`).
fn word_before<'a>(l: &'a str, tail: &str) -> Option<&'a str> {
    let head = l.get(..l.find(tail)?)?;
    let word = head.rsplit(": ").next()?.trim();
    (!word.is_empty() && !word.contains(' ')).then_some(word)
}

/// runc: `exec: "foo": executable file not found in $PATH`, `exec /app/server: no such file or directory`; the
/// shells: `/bin/sh: 1: foo: not found`, `bash: foo: command not found`; `env: 'python3': No such file or directory`.
fn not_found(lines: &[&str], i: usize) -> Option<Found> {
    let l = line(lines, i);
    let low = l.to_ascii_lowercase();
    let t = low.trim_start();
    let (what, exec) = if low.contains("executable file not found") {
        (quoted(l), true)
    } else if t.starts_with("exec ") && low.contains(": no such file or directory") {
        (
            exec_path(l.get(..low.find(": no such file")?).unwrap_or_default()),
            true,
        )
    } else if low.contains(": command not found") {
        (
            word_before(l, ": command not found").map(str::to_owned),
            false,
        )
    } else if low.contains("sh: ") && low.ends_with(": not found") {
        (word_before(l, ": not found").map(str::to_owned), false)
    } else if t.starts_with("env: ") && low.contains("no such file or directory") {
        (quoted(l), false)
    } else {
        return None;
    };
    Some(Found {
        read: Read::NotFound { what, exec },
        quote: quote(lines, &[i]),
    })
}

/// `address already in use` (glibc), `address in use` (musl), Node's `EADDRINUSE`, Docker's `port is already
/// allocated`; the port from that line or the one next to it (Postgres says it in its `HINT` line).
fn port_in_use(lines: &[&str], i: usize) -> Option<Found> {
    let low = line(lines, i).to_ascii_lowercase();
    if !(low.contains("address already in use")
        || low.contains("address in use")
        || low.contains("eaddrinuse")
        || low.contains("port is already allocated"))
    {
        return None;
    }
    let near = [Some(i), Some(i + 1), i.checked_sub(1)];
    let found = near
        .into_iter()
        .flatten()
        .filter(|j| *j < lines.len())
        .find_map(|j| port_in(line(lines, j)).map(|p| (j, p)));
    let shown: Vec<usize> = match found {
        Some((j, _)) if j > i => vec![i, j],
        Some((j, _)) if j < i => vec![j, i],
        _ => vec![i],
    };
    Some(Found {
        read: Read::PortInUse(found.map(|(_, p)| p)),
        quote: quote(lines, &shown),
    })
}

/// The port a line names: `port 5432`, `:8080`, `0.0.0.0:80`, `*:6379`, `:::3000`, `('0.0.0.0', 8000)`. A time of
/// day (`10:00:00`) is not a port: digits after a colon count only when what is before the colon is not digits.
pub(crate) fn port_in(l: &str) -> Option<u16> {
    let low = l.to_ascii_lowercase();
    let lead = |s: &str| -> Option<u16> {
        let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
        let after = s.chars().nth(digits.len());
        let ok = !digits.is_empty() && digits.len() <= 5 && after.is_none_or(|c| c != '.');
        ok.then(|| digits.parse().ok()).flatten().filter(|p| *p > 0)
    };
    for key in ["port ", "', "] {
        if let Some(p) = low
            .match_indices(key)
            .find_map(|(at, _)| lead(low.get(at + key.len()..)?))
        {
            return Some(p);
        }
    }
    low.match_indices(':').find_map(|(at, _)| {
        let before = low.get(..at)?;
        let seg = before.rsplit([' ', '(', '[']).next().unwrap_or_default();
        let seg = seg.rsplit(':').next().unwrap_or_default();
        let digits_only = !seg.is_empty() && seg.chars().all(|c| c.is_ascii_digit());
        if digits_only {
            return None;
        }
        lead(low.get(at + 1..)?)
    })
}

/// `permission denied`, `operation not permitted`, `is not writable`; the path in quotes, or before the `:`.
fn denied(lines: &[&str], i: usize) -> Option<Found> {
    let l = line(lines, i);
    let low = l.to_ascii_lowercase();
    let at = [
        "permission denied",
        "operation not permitted",
        "is not writable",
    ]
    .iter()
    .find_map(|w| low.find(w))?;
    let exec = low.trim_start().starts_with("exec ");
    let head = l.get(..at).unwrap_or_default();
    let path = if exec {
        exec_path(head)
    } else {
        quoted(l).or_else(|| {
            head.trim_end()
                .trim_end_matches(':')
                .rsplit(' ')
                .next()
                .filter(|p| p.starts_with('/'))
                .map(str::to_owned)
        })
    };
    Some(Found {
        read: Read::Denied { path, exec },
        quote: quote(lines, &[i]),
    })
}

/// What a program says when a variable it needs is not set.
const MISSING: [&str; 8] = [
    " is not set",
    " must be set",
    " is required",
    " is not defined",
    " is missing",
    " not specified",
    " must be specified",
    " is empty",
];

/// What goes before a variable a program asks for.
const ASKS: [&str; 6] = [
    "environment variable",
    "env var",
    "please set ",
    "you must set ",
    "you need to set ",
    "keyerror:",
];

/// `DATABASE_URL is not set`, `JWT_SECRET must be set`, `environment variable PORT is required`, `Missing required
/// environment variable: API_KEY`, `KeyError: 'DATABASE_URL'`.
fn env(lines: &[&str], i: usize) -> Option<Found> {
    let l = line(lines, i);
    let low = l.to_ascii_lowercase();
    let strip = |w: &str| {
        w.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .to_owned()
    };
    let before = MISSING.iter().find_map(|m| {
        let head = l.get(..low.find(m)?)?;
        let head = head
            .trim_end()
            .trim_end_matches(" environment variable")
            .trim_end_matches(" env var");
        Some(strip(head.rsplit(' ').next()?)).filter(|w| is_name(w))
    });
    let after = || {
        ASKS.iter().find_map(|a| {
            let rest = l.get(low.find(a)? + a.len()..)?;
            rest.split_whitespace()
                .take(3)
                .map(strip)
                .find(|w| is_name(w))
        })
    };
    let name = before.or_else(after)?;
    Some(Found {
        read: Read::Env(name),
        quote: quote(lines, &[i]),
    })
}

/// Words that mark a line as an error, for quoting the end of a log no rule read.
const ERRORISH: [&str; 11] = [
    "error",
    "fatal",
    "panic",
    "failed",
    "exception",
    "denied",
    "cannot",
    "can't",
    "not found",
    "invalid",
    "refused",
];

/// The end of a log no rule read: its last error line and the one before it, or else its last two lines. `true`
/// when they are error lines.
#[must_use]
pub fn last_lines(lines: &[&str]) -> (Vec<String>, bool) {
    let said: Vec<&str> = lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| l.chars().any(char::is_alphanumeric))
        .collect();
    let err = said.iter().rposition(|l| {
        let low = l.to_ascii_lowercase();
        ERRORISH.iter().any(|w| low.contains(w))
    });
    let (from, to, errors) = match err {
        Some(e) => (e.saturating_sub(1), e + 1, true),
        None => (said.len().saturating_sub(2), said.len(), false),
    };
    let shown = said.get(from..to).unwrap_or_default();
    (shown.iter().map(|l| (*l).to_owned()).collect(), errors)
}

#[cfg(test)]
#[path = "why_read_tests.rs"]
pub(crate) mod tests;
