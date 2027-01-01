//! Why a container stopped, once for every surface (its page and its row in the app, the terminal UI's details):
//! when it exits by itself with a code other than 0, crashes, runs out of memory, or keeps exiting, the cause in plain
//! words, the log line that shows it, and the fix as something to copy or a next step.
//!
//! The cause comes from the engine where it knows (the kernel's out-of-memory kill, a published port another program
//! holds) and else from the container's last log lines ([`crate::why_read`]), which the engine keeps and reads
//! without waking anything. A log no rule reads is said as it is: its last lines and how it ended, never a guess.

use crate::Container;
use crate::invocation::{Invocation, Os};
use crate::why_read::{self, Found, Read};
use doze_containers_proto::control::{ContainerPhase, ImageView, NeedsYouView};

/// How many of its last lines are read: enough for an image's whole start-up error.
pub const TAIL: u64 = 60;

/// What the engine and the log say, gathered by the caller.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    /// Its last log lines, as the engine sends them (a time in front or not).
    pub lines: &'a [String],
    /// The engine's standing notices (`container-keeps-exiting`, `port-taken`).
    pub notices: &'a [NeedsYouView],
    /// The images the engine holds, for the platform an image is built for.
    pub images: &'a [ImageView],
    /// This machine's CPU in the names images use (`arm64`, `amd64`).
    pub arch: &'a str,
    /// The system, for "this Mac".
    pub os: Os,
    /// How the program was typed.
    pub inv: Invocation,
}

/// Why it stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cause {
    /// A database image wants a password: the variable, and the image's name (`Postgres`).
    Password {
        /// `POSTGRES_PASSWORD`.
        var: String,
        /// `Postgres`, `MySQL`, `MariaDB`.
        app: &'static str,
    },
    /// A variable it needs is not set.
    Env(String),
    /// The port it wants is taken. `host`: the engine says a program on this machine holds the published port.
    PortInUse {
        /// The port, when said.
        port: Option<u16>,
        /// The published port on this machine (the engine's notice), not one inside its network.
        host: bool,
    },
    /// Its program is for another type of CPU.
    WrongCpu,
    /// It was refused a file or folder.
    Denied,
    /// Its command, or a program it runs, is not there.
    NotFound,
    /// The kernel killed it for want of memory (the engine says so).
    OutOfMemory,
    /// Nothing says.
    Unknown,
}

/// A fix to copy: what it is, and the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    /// `Add it where the container is made (docker run)`.
    pub says: String,
    /// `-e POSTGRES_PASSWORD=password`.
    pub line: String,
}

/// Why it stopped, said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Why {
    /// The cause.
    pub cause: Cause,
    /// `Postgres needs a password to start`.
    pub title: String,
    /// The few words its row says beside its state (`needs POSTGRES_PASSWORD`); `None` for a cause the row already
    /// says (out of memory) or does not know.
    pub short: Option<String>,
    /// How it ended: `It exited with code 1`, `It keeps exiting: exit code 1, 3 times in 40 s`.
    pub ended: String,
    /// The lines that show it, as written.
    pub quote: Vec<String>,
    /// Where they are from: `from its log`, `from the engine`.
    pub from: &'static str,
    /// What to copy.
    pub fixes: Vec<Fix>,
    /// The next step in words, when there is one.
    pub then: Option<String>,
}

fn notice<'a>(c: &Container, f: &Facts<'a>, kind: &str) -> Option<&'a NeedsYouView> {
    f.notices
        .iter()
        .find(|n| !n.cleared && n.kind == kind && (n.subject == c.id || n.subject == c.name))
}

/// Whether `c` stopped in a way worth saying why: it exited by itself with a code other than 0, crashed, was killed
/// by no one who said so, ran out of memory, keeps exiting, or could not have its port. An exit someone asked for
/// (`docker stop`, ctrl-c) is not.
#[must_use]
pub fn failed(c: &Container, notices: &[NeedsYouView]) -> bool {
    let noticed = notices.iter().any(|n| {
        !n.cleared
            && (n.subject == c.id || n.subject == c.name)
            && matches!(n.kind.as_str(), "container-keeps-exiting" | "port-taken")
    });
    if noticed && c.phase != ContainerPhase::Asleep {
        return true;
    }
    let (ContainerPhase::Exited, Some(code)) = (c.phase, c.exit_code) else {
        return false;
    };
    let asked = c.stopped_by.as_deref().is_some_and(|b| !b.is_empty());
    match crate::ending::Ending::of_container(c, code) {
        crate::ending::Ending::Exited => code != 0,
        crate::ending::Ending::Crashed | crate::ending::Ending::OutOfMemory => true,
        crate::ending::Ending::Killed => !asked,
        crate::ending::Ending::Stopped | crate::ending::Ending::Interrupted => false,
    }
}

/// The log's lines as text: each line's time taken off, escapes and control characters out.
fn texts(f: &Facts<'_>) -> Vec<String> {
    f.lines
        .iter()
        .map(|l| crate::logs::clean(crate::logs::stamped(l, None).1))
        .collect()
}

/// Why `c` stopped; `None` while it has not failed ([`failed`]).
#[must_use]
pub fn why(c: &Container, f: &Facts<'_>) -> Option<Why> {
    if !failed(c, f.notices) {
        return None;
    }
    let keeps = notice(c, f, "container-keeps-exiting");
    let mut lines = texts(f);
    // With no log to read, the engine's notice may carry its last line: `last line: "DATABASE_URL is not set"`.
    if lines.is_empty()
        && let Some(last) = keeps
            .and_then(|n| n.fault.hint.as_deref())
            .and_then(why_read::quoted)
    {
        lines.push(last);
    }
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let ended = ended(c, keeps, f);
    let mut w = if c.oom == Some(true) {
        out_of_memory(c, &refs)
    } else if let Some(n) = notice(c, f, "port-taken") {
        crate::why_fix::host_port(c, n, f)
    } else if let Some(found) = why_read::read(&refs) {
        crate::why_fix::said(c, found, f)
    } else {
        unknown(c, &refs, keeps.is_some())
    };
    w.ended = ended;
    Some(w)
}

fn ended(c: &Container, keeps: Option<&NeedsYouView>, f: &Facts<'_>) -> String {
    if let Some(n) = keeps {
        let detail = n
            .fault
            .message
            .split_once(": ")
            .map_or("", |(_, d)| d)
            .trim();
        return if detail.is_empty() {
            "It keeps exiting".to_owned()
        } else {
            format!("It keeps exiting: {detail}")
        };
    }
    crate::ending::sentence(c, &f.inv).unwrap_or_default()
}

/// A [`Why`] with no fixes yet.
pub(crate) fn plain(cause: Cause, title: String, quote: Vec<String>, from: &'static str) -> Why {
    Why {
        cause,
        title,
        short: None,
        ended: String::new(),
        quote,
        from,
        fixes: Vec::new(),
        then: None,
    }
}

fn out_of_memory(c: &Container, lines: &[&str]) -> Why {
    let (quote, _) = why_read::last_lines(lines);
    let from = if quote.is_empty() {
        NOTHING
    } else {
        "the last lines in its log"
    };
    let title = format!("{} ran out of memory", c.name);
    let mut w = plain(Cause::OutOfMemory, title, quote, from);
    let limit = c.request.resources.memory;
    if limit > 0 {
        let more = crate::why_fix::memory_words(limit.saturating_mul(2));
        w.fixes = crate::why_fix::memory(c, &more);
        w.then = Some(format!(
            "Its limit is {}: the kernel stopped it there. Give it more, or find what grew.",
            crate::why_fix::memory_words(limit)
        ));
    } else {
        w.then = Some(
            "It has no memory limit of its own, so it used what the engine has for every container. Stop what \
             else is awake, or find what grew."
                .to_owned(),
        );
    }
    w
}

/// Said in place of where the lines are from, until a surface has read the log: nothing is said of a log that
/// has not been looked at.
pub const READING: &str = "reading its log…";

/// Said in place of where the lines are from when the log was read to its end and held none.
const NOTHING: &str = "it wrote nothing to its log";

/// Said in place of where the lines are from when the log could not be read: that is not an empty log.
pub const UNREAD: &str = "its log could not be read";

/// `w` as it is said before the container's log has been read: a cause the log would show is not guessed at.
#[must_use]
pub fn before_the_log(mut w: Why) -> Why {
    if w.from == NOTHING {
        w.from = READING;
    }
    w
}

/// `w` as it is said when reading the container's log failed with `why`.
#[must_use]
pub fn unread(mut w: Why, why: &str) -> Why {
    if w.from == NOTHING {
        w.from = UNREAD;
        w.then
            .get_or_insert_with(|| format!("Reading it failed: {why}"));
    }
    w
}

/// The same in one line, where a container's last lines would be: `its log could not be read: <why>`.
#[must_use]
pub fn unread_line(why: &str) -> String {
    format!("{UNREAD}: {why}")
}

fn unknown(c: &Container, lines: &[&str], keeps: bool) -> Why {
    let (quote, errors) = why_read::last_lines(lines);
    let from = match (quote.is_empty(), errors) {
        (true, _) => NOTHING,
        (false, true) => "the last error lines in its log",
        (false, false) => "the last lines in its log",
    };
    let title = if keeps {
        format!("{} keeps stopping", c.name)
    } else {
        format!("{} stopped", c.name)
    };
    plain(Cause::Unknown, title, quote, from)
}

/// What a found rule means for `c`, before its fixes.
pub(crate) fn titled(c: &Container, found: &Found) -> (Cause, String, Option<String>) {
    let name = &c.name;
    match &found.read {
        Read::Password(vars) => {
            let var = main_var(vars);
            let app = app_of(&var);
            let short = format!("needs {var}");
            let title = format!("{app} needs a password to start");
            (Cause::Password { var, app }, title, Some(short))
        }
        Read::Env(var) => (
            Cause::Env(var.clone()),
            format!("{name} needs {var} to start"),
            Some(format!("needs {var}")),
        ),
        Read::PortInUse(port) => (
            Cause::PortInUse {
                port: *port,
                host: false,
            },
            match port {
                Some(p) => format!("Port {p} was already in use where {name} runs"),
                None => format!("A port {name} wants was already in use where it runs"),
            },
            Some(port.map_or_else(
                || "a port is in use".to_owned(),
                |p| format!("port {p} is in use"),
            )),
        ),
        Read::WrongCpu(_) => (
            Cause::WrongCpu,
            format!("{name}'s program is built for another type of CPU"),
            Some("built for another CPU".to_owned()),
        ),
        Read::NotFound { what, .. } => (
            Cause::NotFound,
            match what {
                Some(w) => format!("{w} was not found in {name}"),
                None => format!("{name}'s command was not found"),
            },
            Some(what.as_ref().map_or_else(
                || "command not found".to_owned(),
                |w| format!("{w} not found"),
            )),
        ),
        Read::Denied { path, exec } => (
            Cause::Denied,
            match (path, exec) {
                (Some(p), true) => format!("{p} is not allowed to run"),
                (Some(p), false) => format!("{name} was not allowed to use {p}"),
                (None, _) => format!("{name} was refused a file it needs"),
            },
            Some("permission denied".to_owned()),
        ),
    }
}

/// `w` as lines for a terminal (the live view's details): the cause and how it ended, the quoted lines under a bar,
/// where they are from, each fix's words then its line to copy, and the next step.
#[must_use]
pub fn lines(w: &Why) -> Vec<crate::text::Line> {
    use crate::text::Line;
    use doze_display::Tone;
    let mut head = Line::new().span(Tone::Bad, format!("✗ {}", w.title));
    // How it ended is said above it (the details' sentence), unless it keeps exiting, which only the engine says.
    if w.ended.starts_with("It keeps") {
        head = head.dim(format!(" · {}", w.ended));
    }
    let mut out = vec![head];
    out.extend(
        w.quote
            .iter()
            .map(|q| Line::new().dim("  │ ").text(q.clone())),
    );
    out.push(Line::new().dim(format!("  {}", w.from)));
    for f in &w.fixes {
        out.push(Line::of(format!("  {}", f.says)));
        out.push(Line::new().text("    ").bright(f.line.clone()));
    }
    out.extend(w.then.iter().map(|t| Line::of(format!("  {t}"))));
    out
}

/// The variable to set first: the one that is the password itself (`POSTGRES_PASSWORD`, `MYSQL_ROOT_PASSWORD`).
fn main_var(vars: &[String]) -> String {
    vars.iter()
        .find(|v| v.contains("PASSWORD") && !is_alternative(v))
        .or_else(|| vars.first())
        .cloned()
        .unwrap_or_default()
}

/// An image's other way than a password, that the fix offers labelled as such.
pub(crate) fn is_alternative(var: &str) -> bool {
    ["ALLOW_EMPTY", "RANDOM", "HASH", "HOST_AUTH_METHOD"]
        .iter()
        .any(|w| var.contains(w))
}

/// The image a variable belongs to, as people name it.
fn app_of(var: &str) -> &'static str {
    if var.starts_with("POSTGRES_") {
        "Postgres"
    } else if var.starts_with("MARIADB_") {
        "MariaDB"
    } else if var.starts_with("MYSQL_") {
        "MySQL"
    } else {
        "The image"
    }
}

#[cfg(test)]
#[path = "why_tests.rs"]
mod tests;
