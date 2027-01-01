//! `up`'s progress for each boot, on stderr (Go `bootOne` and `relayBootProgress`): "→ name waking…" as it is asked,
//! the daemon log's slow-part lines (fetching, downloading, verifying, extracting) relayed as they are written, and on
//! a terminal the elapsed seconds on the waking line from 3 s, the line cleared when the answer comes (the "awake" line
//! that ends it is the result, on stdout). An image on its way is said there too, as far as it is; where there is no
//! terminal, on a line of its own now and then. A task that takes long says where its output is. The log is read from where it ended when the boot was asked.

use crate::paint::{Paint, width};
use std::io::{Read as _, Seek as _, SeekFrom, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How often the log is read (Go's ticker).
const EVERY: Duration = Duration::from_millis(250);
/// When the elapsed seconds start to show.
const TICK_FROM: Duration = Duration::from_secs(3);
/// When a task that still runs says where its output is.
const OUTPUT_FROM: Duration = Duration::from_secs(10);
/// How often the image on its way is said where each time is one more line (a log of CI).
const IMAGE_EVERY: Duration = Duration::from_secs(10);
/// How wide a terminal is that does not say.
const WIDE: usize = 80;
/// The daemon's own prefixes, stripped so a relayed line reads as the CLI's.
const PREFIXES: [&str; 6] = ["doze daemon: ", "doze: ", "› ", "→ ", "✓ ", "✗ "];
const CLEAR: &str = "\r\x1b[K";

/// One boot's progress.
pub(crate) struct Boot {
    log: PathBuf,
    offset: u64,
    pending: Vec<u8>,
    status: String,
    /// The columns `status` takes.
    width: usize,
    tty: bool,
    paint: Paint,
    start: Instant,
    read: Instant,
    /// What was said last of the image it waits for, and when, where there is no terminal.
    image: Option<(Instant, String)>,
    /// The log says how far a download is.
    figures: bool,
    /// Where a task's output is, until it is said.
    output: Option<String>,
}

impl Boot {
    /// Says "→ name waking…" (left open on a terminal, for the tick) and marks where the log ends.
    pub(crate) fn begin(
        err: &mut dyn Write,
        paint: Paint,
        log: (PathBuf, bool),
        name: &str,
    ) -> Boot {
        let (log, tty) = log;
        let status = format!("{} {name} waking…", paint.dim("→"));
        let _ = if tty {
            write!(err, "{status}")
        } else {
            writeln!(err, "{status}")
        };
        let _ = err.flush();
        let offset = std::fs::metadata(&log).map_or(0, |m| m.len());
        let now = Instant::now();
        Boot {
            log,
            offset,
            pending: Vec::new(),
            status,
            width: width(&format!("→ {name} waking…")),
            tty,
            paint,
            start: now,
            read: now,
            image: None,
            figures: false,
            output: None,
        }
    }

    /// It is the task `name`, whose work is its output.
    pub(crate) fn is_task(&mut self, name: &str) {
        self.output = Some(format!("still running; doze logs {name} shows its output"));
    }

    /// Called while the answer is awaited: every 250 ms, the new progress lines, then the tick with how far the `image`
    /// is that it waits for.
    pub(crate) fn poll(&mut self, err: &mut dyn Write, image: Option<&str>) {
        if self.read.elapsed() < EVERY {
            return;
        }
        self.read = Instant::now();
        let lines = self.new_lines();
        let mut lines: Vec<&str> = lines.iter().filter_map(|l| relayed(l)).collect();
        let works = image.is_none() && self.start.elapsed() >= OUTPUT_FROM;
        let output = if works { self.output.take() } else { None };
        self.figures |= lines.iter().any(|l| l.starts_with("still downloading "));
        lines.extend(output.as_deref());
        for line in lines {
            let msg = format!("  {}", self.paint.dim(&format!("› {line}")));
            let _ = if self.tty {
                writeln!(err, "{CLEAR}{msg}")
            } else {
                writeln!(err, "{msg}")
            };
        }
        let news = |image: &&str| match &self.image {
            Some((at, last)) => at.elapsed() >= IMAGE_EVERY && last != image,
            None => true,
        };
        // What is waited for is this download, which the log says better.
        let twice = |image: &&str| self.figures && image.starts_with("downloading ");
        let more = image.filter(|_| !self.tty).filter(news);
        if let Some(image) = more.filter(|image| !twice(image)) {
            self.image = Some((Instant::now(), image.to_owned()));
            let _ = writeln!(err, "  {}", self.paint.dim(&format!("› {image}")));
        }
        let elapsed = self.start.elapsed();
        if self.tty && elapsed >= TICK_FROM {
            let mut tick = format!(" {}s", elapsed.as_secs());
            if let Some(image) = image {
                // The line is drawn over itself, which one that wraps cannot be.
                let room = columns().saturating_sub(self.width + width(&tick) + 4);
                tick.push_str(" · ");
                tick.push_str(&cut(image, room));
            }
            let _ = write!(err, "{CLEAR}{}{}", self.status, self.paint.dim(&tick));
        }
        let _ = err.flush();
    }

    /// The answer came: the open waking line is cleared on a terminal (the result line replaces it). What the daemon said
    /// with the answer, that it is awake and its port shut, is not lost.
    pub(crate) fn end(mut self, err: &mut dyn Write) {
        if self.tty {
            let _ = write!(err, "{CLEAR}");
        }
        for line in self.new_lines().iter().filter(|l| l.contains(SHUT)) {
            let line = relayed(line).unwrap_or(line);
            let _ = writeln!(err, "  {}", self.paint.dim(&format!("› {line}")));
        }
        let _ = err.flush();
    }

    /// The complete lines written since the last read; a partial last line waits for its end.
    fn new_lines(&mut self) -> Vec<String> {
        let Ok(mut f) = std::fs::File::open(&self.log) else {
            return Vec::new();
        };
        let mut buf = Vec::new();
        if f.seek(SeekFrom::Start(self.offset)).is_err() || f.read_to_end(&mut buf).is_err() {
            return Vec::new();
        }
        self.offset += buf.len() as u64;
        self.pending.extend_from_slice(&buf);
        let Some(last) = self.pending.iter().rposition(|b| *b == b'\n') else {
            return Vec::new();
        };
        let rest = self.pending.split_off(last + 1);
        let done = std::mem::replace(&mut self.pending, rest);
        String::from_utf8_lossy(&done)
            .split('\n')
            .map(|l| l.trim_end_matches('\r'))
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

/// Of a container that runs, and that nobody can reach at its port, or at one of its image's.
const SHUT: &str = ", but nothing listens on ";

/// How wide the terminal is.
fn columns() -> usize {
    #[cfg(unix)]
    let size = doze_os::terminal::size();
    #[cfg(not(unix))]
    let size: Option<(u16, u16)> = None;
    wide(size)
}

/// The columns of a terminal of `size`. One that a program made and never sized says 0.
fn wide(size: Option<(u16, u16)>) -> usize {
    match size {
        Some((columns @ 1.., _)) => usize::from(columns),
        _ => WIDE,
    }
}

/// `s`, with its end left out when it takes more than `room` columns.
fn cut(s: &str, room: usize) -> std::borrow::Cow<'_, str> {
    if width(s) <= room {
        return s.into();
    }
    let mut out: String = s.chars().take(room.saturating_sub(1)).collect();
    out.push('…');
    out.into()
}

/// A daemon log line as `up` relays it, without the daemon's prefix; `None` for one it does not relay.
pub(crate) fn relayed(line: &str) -> Option<&str> {
    progress_line(line).then(|| {
        // The engine's own lines have the time before what they say.
        let line = line.split_once(" warning: ").map_or(line, |(_, l)| l);
        PREFIXES
            .iter()
            .fold(line, |l, p| l.strip_prefix(p).unwrap_or(l))
    })
}

/// The log lines worth relaying during a boot (Go `bootProgressLine`): the slow parts, and what a container that takes
/// long is waiting for, or has a port for in vain; not the supervision chatter.
fn progress_line(line: &str) -> bool {
    // The daemon's last line, which the error then says.
    if line.contains(doze_config::error::UNREACHED) {
        return false;
    }
    if doze_daemon::container::unfinished::is_warning(line) {
        return true;
    }
    [
        "downloading",
        "verifying",
        "fetching",
        "extracting",
        "is not ready yet: ",
        // What an earlier daemon left is stopped before anything starts.
        "a stopped daemon left behind",
        doze_daemon::container::LEFT_AT_WORK,
        "still waiting for ",
        SHUT,
        // The daemon of the shared containers.
        "does not answer yet: ",
    ]
    .iter()
    .any(|w| line.contains(w))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_that_does_not_say_how_wide_it_is_has_80_columns() {
        for (size, columns) in [
            (Some((120, 40)), 120),
            (Some((1, 1)), 1),
            (Some((0, 0)), WIDE),
            (None, WIDE),
        ] {
            assert_eq!(wide(size), columns, "{size:?}");
        }
    }

    /// The start of a stack that waits for the daemon of the shared containers says so.
    #[test]
    fn a_silent_daemon_of_shared_containers_is_relayed() {
        let who = "shared containers: doze's daemon for shared containers (pid 7)";
        let line = format!("{who} does not answer yet: it said nothing for 5s");
        assert_eq!(relayed(&format!("doze daemon: {line}")), Some(&*line));
    }

    /// In a log every line stays: the count that moves each second is said every ten.
    #[test]
    fn without_a_terminal_an_image_is_said_now_and_then() {
        let log = std::env::temp_dir().join("dz-no-such-log");
        let mut err = Vec::new();
        let mut b = Boot::begin(&mut err, Paint::new(false), (log, false), "db");
        for second in 0..25 {
            b.read = Instant::now().checked_sub(EVERY).unwrap();
            b.poll(&mut err, Some(&format!("pulling db:8 · {second} of 25 MB")));
            // A second goes by.
            let (at, _) = b.image.as_mut().unwrap();
            *at = at.checked_sub(Duration::from_secs(1)).unwrap();
        }
        let said = String::from_utf8(err).unwrap();
        let said: Vec<&str> = said.lines().skip(1).collect();
        let line = |n: u8| format!("  › pulling db:8 · {n} of 25 MB");
        assert_eq!(said, [0, 10, 20].map(line));
    }

    /// A download is in the log with its figures, and is what the start waits for too.
    #[test]
    fn a_download_is_said_once() {
        let log = std::env::temp_dir().join(format!("dz-download-{}", std::process::id()));
        std::fs::write(&log, "").unwrap();
        let mut err = Vec::new();
        let mut b = Boot::begin(&mut err, Paint::new(false), (log.clone(), false), "db");
        for n in 0..3 {
            if n > 0 {
                let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
                writeln!(f, "doze: still downloading http://a/b: {n}.0 of 3.0 MB").unwrap();
            }
            b.read = Instant::now().checked_sub(EVERY).unwrap();
            if let Some((at, _)) = &mut b.image {
                *at = at.checked_sub(IMAGE_EVERY).unwrap();
            }
            b.poll(&mut err, Some(&format!("downloading http://a/b · {n}0s")));
        }
        std::fs::remove_file(&log).unwrap();
        let said = String::from_utf8(err).unwrap();
        let said: Vec<&str> = said.lines().skip(1).collect();
        assert_eq!(
            said,
            [
                "  › downloading http://a/b · 00s",
                "  › still downloading http://a/b: 1.0 of 3.0 MB",
                "  › still downloading http://a/b: 2.0 of 3.0 MB"
            ]
        );
    }

    /// It comes with the answer, after the last look at the log.
    #[test]
    fn a_shut_port_is_said_although_the_start_is_over() {
        for said in [
            "db is awake by its `ready` check, but nothing listens on its port 5432",
            "db is awake, but nothing listens on port 5432 of its image",
        ] {
            let log = std::env::temp_dir().join(format!("dz-shut-{}", std::process::id()));
            std::fs::write(&log, "").unwrap();
            let mut err = Vec::new();
            let b = Boot::begin(&mut err, Paint::new(false), (log.clone(), false), "db");
            std::fs::write(&log, format!("doze daemon: {said}\nsupervising db\n")).unwrap();
            b.end(&mut err);
            std::fs::remove_file(&log).unwrap();
            let err = String::from_utf8(err).unwrap();
            assert_eq!(err, format!("→ db waking…\n  › {said}\n"));
        }
    }

    #[test]
    fn a_line_is_relayed_without_who_says_it_and_when() {
        for it in [
            "stopping 1 process a stopped daemon left behind (pid 7), waiting up to 120s for each to finish",
            "still waiting for pid 7 to stop (3s so far)",
            &format!(
                "db{}: waiting for it to finish (3s so far, 120s at most)",
                doze_daemon::container::LEFT_AT_WORK
            ),
        ] {
            assert_eq!(relayed(&format!("doze daemon: {it}")), Some(it));
        }
        let it = "web is not ready yet: it listens on :3000, not on $PORT (1)";
        for line in [
            format!("doze daemon: {it}"),
            format!("2026-12-28T19:43:28.271218Z warning: {it}"),
        ] {
            assert_eq!(relayed(&line), Some(it));
        }
        assert_eq!(relayed("doze daemon: supervising web"), None);
    }

    #[test]
    fn relays_the_slow_parts_once_each_and_waits_for_a_line_to_end() {
        let dir = std::env::temp_dir().join(format!("dz-progress-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("doze.log");
        std::fs::write(&log, "doze: downloading before the boot\n").unwrap();
        let mut err = Vec::new();
        let mut b = Boot::begin(&mut err, Paint::new(false), (log.clone(), false), "db");
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        f.write_all(b"doze: downloading viewdb 8.1\nsupervising db\n\xff verifying")
            .unwrap();
        b.read = Instant::now().checked_sub(EVERY).unwrap();
        b.poll(&mut err, Some("pulling viewdb:8 · 1 of 4 layers"));
        f.write_all(b" sha256\r\n").unwrap();
        b.read = Instant::now().checked_sub(EVERY).unwrap();
        b.poll(&mut err, Some("pulling viewdb:8 · 1 of 4 layers"));
        b.end(&mut err);
        let mut task = Boot::begin(&mut Vec::new(), Paint::new(false), (log, false), "build");
        task.is_task("build");
        let mut poll = |ago: Duration, image| {
            let mut err = Vec::new();
            task.start = Instant::now().checked_sub(ago).unwrap();
            task.read = Instant::now().checked_sub(EVERY).unwrap();
            task.poll(&mut err, image);
            String::from_utf8(err).unwrap()
        };
        let output = "  › still running; doze logs build shows its output\n";
        assert_eq!(poll(EVERY, None), "");
        assert!(!poll(OUTPUT_FROM, Some("pulling go:1")).contains("output"));
        assert_eq!(poll(OUTPUT_FROM, None), output);
        assert_eq!(poll(OUTPUT_FROM, None), "", "said once");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            String::from_utf8(err).unwrap(),
            "→ db waking…\n  › downloading viewdb 8.1\n  › pulling viewdb:8 · 1 of 4 layers\n  › \u{fffd} verifying sha256\n"
        );
    }
}
