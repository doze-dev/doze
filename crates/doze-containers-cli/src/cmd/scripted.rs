//! For tests: a whole `dzc` command line run against the scripted engine, on a machine that has what the test gives it
//! (which streams are terminals, when Ctrl-C is pressed, whether the output's reader is there).
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::{Host, Invocation, Io, Signal, Terminals};
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::cell::Cell;
use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A container's id for `name`: its name, then zeros.
pub(crate) fn id(name: &str) -> String {
    format!("{name:0<64}")
}

/// A container as the engine says it, `more` laid over its fields.
pub(crate) fn container(name: &str, phase: &str, more: Value) -> Value {
    let mut c = json!({
        "id": id(name), "name": name, "image": "alpine", "phase": phase,
        "image_digest": format!("sha256:{}", "b".repeat(64)), "created_ms": 1,
        "request": {}, "sleep": {"rule": "default"},
    });
    let fields = c.as_object_mut().unwrap();
    fields.extend(more.as_object().cloned().unwrap_or_default());
    c
}

/// A script's line that answers `op` with `ok`, every time.
pub(crate) fn always(op: &str, ok: Value) -> String {
    json!({"on": op, "repeat": true, "frames": [{"ok": ok}]}).to_string()
}

/// A script's line that refuses `op`, every time.
pub(crate) fn refuses(op: &str, code: &str, message: &str) -> String {
    let err = json!({"code": code, "message": message});
    json!({"on": op, "repeat": true, "frames": [{"err": err}]}).to_string()
}

/// A script's line with how the container `name` ended: its exit code and its removal, as Docker's events say them.
pub(crate) fn ended(name: &str, code: i32) -> String {
    let actor = json!({"ID": id(name), "Attributes": {"exitCode": code.to_string()}});
    let events = json!([{"Action": "die", "Actor": actor}, {"Action": "destroy", "Actor": actor}]);
    json!({"on": "docker", "when": {"path": "/events"}, "repeat": true, "frames": events})
        .to_string()
}

/// The same, once the engine was asked for `op`.
pub(crate) fn ended_after(op: &str, name: &str, code: i32) -> String {
    let mut line: Value = serde_json::from_str(&ended(name, code)).unwrap();
    line["after"] = op.into();
    line.to_string()
}

/// A script's lines that inspect `c`, by its name and by its id.
pub(crate) fn known(c: &Value) -> [String; 2] {
    ["name", "id"].map(|k| {
        let ok = json!({"container": c});
        json!({"on": "container.inspect", "when": {"container": c[k]}, "repeat": true, "frames": [{"ok": ok}]})
            .to_string()
    })
}

/// The run of a command line, and what its machine is.
pub(crate) struct Scripted {
    dir: PathBuf,
    pub(crate) engine: FakeEngine,
    pub(crate) term: Terminals,
    /// When Ctrl-C is pressed, counted from the run's start.
    pub(crate) presses: Vec<Duration>,
    /// What this run is told, and when, counted from its start.
    pub(crate) told: Vec<(Duration, Signal)>,
    /// How often the terminal's size was asked for.
    pub(crate) sized: Cell<usize>,
    /// The terminal is in raw mode.
    pub(crate) raw: Arc<AtomicBool>,
    /// Standard output's reader is gone.
    pub(crate) gone: bool,
    /// The keys typed, and when, counted from the first read; the input ends a second after the last.
    pub(crate) typed: Vec<(Duration, u8)>,
    /// What standard input is, when nothing is typed.
    pub(crate) input: Vec<u8>,
    /// Standard input fails before its end.
    pub(crate) input_breaks: bool,
    pub(crate) size: Option<(u16, u16)>,
    /// How often it has one, until it has gone.
    pub(crate) sizes: usize,
    /// It is set to 0 by 0 once it was asked that often.
    pub(crate) no_size_after: usize,
}

/// Keys that come in their time.
struct Typed(Instant, std::vec::IntoIter<(Duration, u8)>);

impl Read for Typed {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some((at, key)) = self.1.next() else {
            std::thread::sleep(Duration::from_secs(1));
            return Ok(0);
        };
        std::thread::sleep(at.saturating_sub(self.0.elapsed()));
        buf[0] = key;
        Ok(1)
    }
}

/// An input that fails before its end.
struct Broken;

impl Read for Broken {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("the disk is gone"))
    }
}

/// An output whose reader leaves after `left` writes, as `head` does: what it read is kept.
pub(crate) struct Head {
    pub(crate) read: String,
    pub(crate) left: usize,
}

impl Head {
    pub(crate) fn new(left: usize) -> Head {
        let read = String::new();
        Head { read, left }
    }
}

impl Write for Head {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.left = self.left.checked_sub(1).ok_or(ErrorKind::BrokenPipe)?;
        self.read.push_str(&String::from_utf8_lossy(bytes));
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// An output that takes nothing, for a reason that is not its reader's.
pub(crate) struct Full;

impl Write for Full {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("the disk is full"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A terminal in raw mode, until dropped.
struct Raw(Arc<AtomicBool>);

impl Drop for Raw {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

struct Machine<'a>(&'a Scripted, Instant);

impl Host for Machine<'_> {
    fn var(&self, name: &str) -> Option<String> {
        (name == doze_containers_client::place::RUN_VAR)
            .then(|| self.0.dir.join("run").display().to_string())
    }
    fn utc_offset(&self) -> Option<i32> {
        Some(0)
    }
    fn interrupt(&self) -> Box<dyn Fn() -> bool> {
        let (seen, start) = (Cell::new(0), self.1);
        let presses = self.0.presses.clone();
        Box::new(move || {
            let due = presses
                .get(seen.get())
                .is_some_and(|at| start.elapsed() >= *at);
            seen.set(seen.get() + usize::from(due));
            due
        })
    }
    fn signals(&self) -> Box<dyn Fn() -> Option<Signal>> {
        let told = self.0.told.clone();
        if told.is_empty() {
            return crate::ctrl_c_alone(self.interrupt());
        }
        let (start, seen) = (self.1, Cell::new(0));
        Box::new(move || {
            let (_, signal) = told.get(seen.get()).filter(|t| start.elapsed() >= t.0)?;
            seen.set(seen.get() + 1);
            Some(*signal)
        })
    }
    fn raw_terminal(&self) -> Option<Box<dyn Send>> {
        self.0.raw.store(true, Ordering::SeqCst);
        Some(Box::new(Raw(Arc::clone(&self.0.raw))))
    }
    fn reader_gone(&self) -> bool {
        self.0.gone
    }
    fn stdin(&self) -> Option<Box<dyn Read + Send>> {
        if self.0.input_breaks {
            return Some(Box::new(Broken));
        }
        let typed = self.0.typed.clone();
        Some(match typed.is_empty() {
            true => Box::new(std::io::Cursor::new(self.0.input.clone())),
            false => Box::new(Typed(Instant::now(), typed.into_iter())),
        })
    }
    fn terminal_size(&self) -> Option<(u16, u16)> {
        let asked = self.0.sized.get();
        self.0.sized.set(asked + 1);
        let size = self.0.size.filter(|_| asked < self.0.sizes);
        match asked < self.0.no_size_after {
            true => size,
            false => size.map(|_| (0, 0)),
        }
    }
}

impl Drop for Scripted {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Scripted {
    /// An awake engine that answers `lines`; `tag` names this test's folder.
    pub(crate) fn new(tag: &str, lines: &[String]) -> Scripted {
        // A socket's path is short.
        let dir = PathBuf::from("/tmp").join(format!("dzc-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let status =
            json!({"vm": "awake", "footprint_bytes": 0, "running": 0, "version": "0.1.11"});
        let mut script = vec![json!({"hello": {"proto": 1, "version": "0.1.11"}}).to_string()];
        script.extend_from_slice(lines);
        script.push(always("engine.status", json!({"engine": status})));
        script.push(always("events", json!({"done": {}})));
        let engine = FakeEngine::start(&dir.join("run"), &script.join("\n")).unwrap();
        Scripted {
            dir,
            engine,
            term: Terminals::default(),
            presses: Vec::new(),
            told: Vec::new(),
            sized: Cell::new(0),
            raw: Arc::default(),
            gone: false,
            typed: Vec::new(),
            input: Vec::new(),
            input_breaks: false,
            size: None,
            sizes: usize::MAX,
            no_size_after: usize::MAX,
        }
    }

    /// The engine ends, its socket with it.
    pub(crate) fn stops(&mut self) {
        let hello = json!({"hello": {"proto": 1, "version": "0.1.11"}}).to_string();
        self.engine = FakeEngine::start(&self.dir.join("other"), &hello).unwrap();
    }

    /// A file under the run's Doze home.
    pub(crate) fn home_file(&self, path: &str, text: &str) {
        let at = self.dir.join("home").join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    /// The exit code of `dzc <args>`, its output written to `out` and `err`.
    pub(crate) fn runs(&self, args: &[&str], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
        let host = Machine(self, Instant::now());
        let mut io = Io {
            host: &host,
            out,
            err,
            term: self.term,
            home: self.dir.join("home"),
            version: "0.1.0",
        };
        let argv = std::iter::once("dzc").chain(args.iter().copied());
        let argv = argv.map(Into::into).collect();
        crate::standalone::main(argv, &Invocation::dzc(), &mut io)
    }

    /// `dzc <args>`: its exit code, standard output and standard error.
    pub(crate) fn dzc(&self, args: &[&str]) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = self.runs(args, &mut out, &mut err);
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        (code, text(out), text(err))
    }

    /// The requests for `op`, in order.
    pub(crate) fn asked(&self, op: &str) -> Vec<Value> {
        let seen = self.engine.seen().into_iter();
        let all = seen.filter_map(|l| serde_json::from_str::<Value>(&l).ok());
        all.filter(|r| r["op"] == op).collect()
    }
}
