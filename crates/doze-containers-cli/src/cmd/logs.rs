//! `logs [-f] [-n N]`: the engine's own log (the daemon, the VM's boot, the agent), which the daemon
//! keeps in two segments (`engine.log` and `engine.log.1` before it, W2's `daemonlog`): read from the file, so it
//! works with the engine stopped and never wakes anything. `-f` follows `engine.log` and, when the daemon moves it to
//! `engine.log.1` and starts a new one, reads what was left in the old file before going on with the new.
//!
//! A line is `2026-12-04T09:12:44.210Z <text>`; `-o json` prints each as a `LogLine` document (NDJSON).

use super::Run;
use crate::args::EngineLogs;
use crate::out::{Done, Outcome, SCHEMA, View, text};
use crate::place;
use doze_containers_view::problem::{Problem, codes};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Lines from the end when `-n` is not given.
const TAIL: usize = 200;
/// How often `-f` looks for more.
const TICK: Duration = Duration::from_millis(200);

fn previous(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".1");
    PathBuf::from(name)
}

/// One line for the mode: as written for a person (the stamp dim), or a `LogLine` document.
fn emit(x: &mut Run<'_, '_>, line: &str) -> std::io::Result<()> {
    let line = line.trim_end_matches(['\n', '\r']);
    let (at, rest) = match line.split_once(' ') {
        Some((at, rest))
            if at.len() >= 20 && at.ends_with('Z') && at.as_bytes().get(4) == Some(&b'-') =>
        {
            (Some(at), rest)
        }
        _ => (None, line),
    };
    if x.mode.v2 {
        let mut doc = serde_json::Map::new();
        for (k, v) in [
            ("schema", SCHEMA),
            ("kind", "LogLine"),
            ("source", "engine"),
            ("text", rest),
        ] {
            doc.insert(k.into(), v.into());
        }
        if let Some(at) = at {
            doc.insert("at".into(), at.into());
        }
        let doc = serde_json::Value::Object(doc);
        return writeln!(x.io.out, "{}", text(doc, false));
    }
    let p = x.mode.out();
    match at {
        Some(at) => writeln!(x.io.out, "{} {rest}", p.dim(at)),
        None => writeln!(x.io.out, "{rest}"),
    }
}

/// The last `n` lines of the two segments, oldest first.
fn last_lines(log: &Path, n: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for path in [previous(log), log.to_path_buf()] {
        if let Ok(f) = File::open(&path) {
            lines.extend(BufReader::new(f).lines().map_while(Result::ok));
        }
    }
    let skip = lines.len().saturating_sub(n);
    lines.split_off(skip)
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

pub(crate) fn run(x: &mut Run<'_, '_>, a: &EngineLogs) -> Outcome {
    let place = place::of(x.io);
    let log = place.log.clone();
    if !log.exists() && !previous(&log).exists() {
        let d = Problem::new(
            codes::ENGINE_DOWN,
            format!("there is no engine log at {}", log.display()),
        );
        return Err(if place.system {
            d.note("the engine runs as a system service here and logs to the journal")
                .fix("journalctl -u doze-containers")
        } else {
            d.note("the engine has not run under this Doze home yet")
                .fix(crate::place::start(x).0)
        });
    }
    for line in last_lines(&log, a.tail.unwrap_or(TAIL)) {
        if emit(x, &line).is_err() {
            return Ok(streamed());
        }
    }
    let _ = x.io.out.flush();
    if a.follow {
        follow(x, &log);
    }
    Ok(streamed())
}

/// Follows `log` from its end until Ctrl-C, across rotations.
fn follow(x: &mut Run<'_, '_>, log: &Path) {
    let interrupted = x.io.host.interrupt();
    let mut open = File::open(log).ok().map(|mut f| {
        let _ = f.seek(SeekFrom::End(0));
        (identity(log), BufReader::new(f))
    });
    let mut partial = String::new();
    loop {
        if interrupted() || x.io.host.reader_gone() {
            return;
        }
        if let Some((_, reader)) = open.as_mut()
            && drain(x, reader, &mut partial).is_err()
        {
            return;
        }
        // Rotated: the file we read is now engine.log.1 (or gone) and engine.log is a new one. What was left in the
        // old one was read just above; the new one is read from its start.
        let now = identity(log);
        let moved = match &open {
            Some((id, _)) => now.is_some() && now != *id,
            None => now.is_some(),
        };
        if moved {
            if let Some((_, reader)) = open.as_mut() {
                let _ = drain(x, reader, &mut partial);
            }
            open = File::open(log).ok().map(|f| (now, BufReader::new(f)));
            continue;
        }
        std::thread::sleep(TICK);
    }
}

/// Everything readable now; a line without its newline yet waits in `partial`.
fn drain(
    x: &mut Run<'_, '_>,
    reader: &mut BufReader<File>,
    partial: &mut String,
) -> std::io::Result<()> {
    let mut buf = Vec::new();
    reader.read_to_end(&mut buf)?;
    if buf.is_empty() {
        return Ok(());
    }
    partial.push_str(&String::from_utf8_lossy(&buf));
    while let Some(at) = partial.find('\n') {
        let line: String = partial.drain(..=at).collect();
        emit(x, &line)?;
    }
    x.io.out.flush()
}

fn streamed() -> Done {
    Done {
        view: View::Streamed,
        problem: None,
    }
}
