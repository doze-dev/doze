//! For tests: a whole `dzc` command line run against the scripted engine, on a machine that has what the test gives it
//! (which streams are terminals, when Ctrl-C is pressed, whether the output's reader is there).
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::{Host, Invocation, Io, Terminals};
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::cell::Cell;
use std::io::{Read, Write};
use std::path::PathBuf;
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
    fn stdin(&self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(std::io::empty()))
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
        let engine = FakeEngine::start(&dir.join("run"), &script.join("\n")).unwrap();
        Scripted {
            dir,
            engine,
            term: Terminals::default(),
            presses: Vec::new(),
        }
    }

    /// The exit code of `dzc <args>`, its output written to `out` and `err`.
    pub(crate) fn into(&self, args: &[&str], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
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
        let code = self.into(args, &mut out, &mut err);
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        (code, text(out), text(err))
    }

    /// Whether the engine was asked for `op`.
    pub(crate) fn asked(&self, op: &str) -> bool {
        self.engine.ops().iter().any(|o| o == op)
    }
}
