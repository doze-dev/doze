//! A scripted containers engine on a real Unix socket (control protocol 1), as `doze-control`'s fixture daemon is
//! for stacks: `tests/fixtures/engine/<name>.ndjson` holds the engine's hello on its first line, then one line per
//! answer, `{"on": "<op>", "when": {<field>: <value>}, "frames": [<frame without its id>, …]}`. A request takes the
//! first unused line for its op whose `when` fields it has (`null`: it has not); a line with `"repeat": true` is never
//! used up; each frame is sent with the request's id. A request with no line
//! gets `internal`. Every connection is served (a watch opens a second; doctor several).
#![allow(dead_code)]

use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

struct Line {
    on: String,
    /// Fields the request must have (`null`: must not have).
    when: serde_json::Map<String, Value>,
    frames: Vec<Value>,
    repeat: bool,
    used: bool,
}

/// The engine, serving until dropped (its socket is removed with the sandbox).
pub(crate) struct FixtureEngine {
    /// Each request line received, in order.
    pub seen: Arc<Mutex<Vec<String>>>,
}

impl FixtureEngine {
    /// Serves the script `name` at `run/engine.sock`, with `run/docker.sock` a second name for it.
    pub(crate) fn start(run: &Path, name: &str) -> FixtureEngine {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/engine/{name}.ndjson"));
        let text =
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut lines = text
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with("//"));
        let hello = lines.next().unwrap().to_owned();
        let script: Vec<Line> = lines
            .map(|l| {
                let v: Value =
                    serde_json::from_str(l).unwrap_or_else(|e| panic!("{name}: {e}: {l}"));
                Line {
                    on: v["on"].as_str().unwrap().to_owned(),
                    when: v["when"].as_object().cloned().unwrap_or_default(),
                    frames: v["frames"].as_array().cloned().unwrap_or_default(),
                    repeat: v["repeat"].as_bool().unwrap_or(false),
                    used: false,
                }
            })
            .collect();
        std::fs::create_dir_all(run).unwrap();
        let sock = run.join("engine.sock");
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).unwrap();
        let _ = std::fs::remove_file(run.join("docker.sock"));
        std::os::unix::fs::symlink("engine.sock", run.join("docker.sock")).unwrap();
        let script = Arc::new(Mutex::new(script));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen2 = Arc::clone(&seen);
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { return };
                let (script, seen, hello) =
                    (Arc::clone(&script), Arc::clone(&seen2), hello.clone());
                std::thread::spawn(move || serve(conn, &script, &seen, &hello));
            }
        });
        FixtureEngine { seen }
    }
}

fn serve(
    conn: std::os::unix::net::UnixStream,
    script: &Mutex<Vec<Line>>,
    seen: &Mutex<Vec<String>>,
    hello: &str,
) {
    let mut out = conn.try_clone().unwrap();
    let mut reader = BufReader::new(conn);
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    if writeln!(out, "{hello}").is_err() {
        return;
    }
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        seen.lock().unwrap().push(line.trim_end().to_owned());
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            return;
        };
        let id = req["id"].clone();
        let op = req["op"].as_str().unwrap_or_default().to_owned();
        if op == "cancel" {
            continue;
        }
        let frames = {
            let mut s = script.lock().unwrap();
            let fits = |l: &Line| {
                l.when
                    .iter()
                    .all(|(k, want)| req.get(k).unwrap_or(&Value::Null) == want)
            };
            match s
                .iter_mut()
                .find(|l| l.on == op && (l.repeat || !l.used) && fits(l))
            {
                Some(l) => {
                    l.used = true;
                    l.frames.clone()
                }
                None => vec![
                    serde_json::json!({"err": {"code": "internal", "message": format!("the fixture has no answer for {op}")}}),
                ],
            }
        };
        for mut f in frames {
            f["id"] = id.clone();
            if writeln!(out, "{f}").is_err() {
                return;
            }
        }
    }
}
