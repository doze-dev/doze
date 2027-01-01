//! A scripted containers engine on a real Unix socket (control protocol 1), for tests: the one fake every client
//! is tested against (`doze containers`, the app's hub), behind the `test-support` feature.
//!
//! A script is lines of JSON: the engine's hello first, then one line per answer,
//! `{"on": "<op>", "when": {<field>: <value>}, "frames": [<frame without its id>, …]}`. A request takes the first
//! unused line for its op whose `when` fields it has (`null`: it has not); a line with `"repeat": true` is never
//! used up; each frame is sent with the request's id. A request with no line gets `internal`. Blank lines and
//! lines that start `//` are skipped. Every connection is served (a watch opens a second; doctor several).
//!
//! A stream that a line leaves open (its frames do not finish with `end`) can be written to afterwards:
//! [`FakeEngine::push`] sends a frame to every open stream of an op, as an engine sends an event when something
//! happens. Like a real daemon, the fake holds `daemon.lock` in its run directory for as long as it lives.

use doze_local::{LocalListener, LocalStream};
use serde_json::Value;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

struct Line {
    on: String,
    /// Fields the request must have (`null`: must not have).
    when: serde_json::Map<String, Value>,
    frames: Vec<Value>,
    /// A stream connection's bytes, as they are (`"raw"`).
    raw: Option<String>,
    /// The op that has to be asked for before a Docker request has its frames.
    after: Option<String>,
    /// What is sent into a stream is read to its end before it is answered.
    takes: bool,
    repeat: bool,
    used: bool,
}

/// A stream a request left open.
struct Open {
    op: String,
    id: Value,
    out: LocalStream,
}

#[derive(Default)]
struct Shared {
    script: Vec<Line>,
    seen: Vec<String>,
    open: Vec<Open>,
    /// Every connection, to hang up on when the engine goes.
    conns: Vec<Arc<LocalStream>>,
    /// The ops whose answers are kept back.
    held: std::collections::BTreeSet<String>,
    /// What was sent into the last stream that takes it.
    taken: Vec<u8>,
    gone: bool,
}

fn lock(m: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn bad(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn parse(text: &str) -> io::Result<(String, Vec<Line>)> {
    let mut lines = text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with("//"));
    let hello = lines
        .next()
        .ok_or_else(|| bad("the script has no hello".to_owned()))?
        .to_owned();
    let mut script = Vec::new();
    for l in lines {
        script.push(line(l)?);
    }
    Ok((hello, script))
}

fn line(l: &str) -> io::Result<Line> {
    let v: Value = serde_json::from_str(l).map_err(|e| bad(format!("{e}: {l}")))?;
    let on = v
        .get("on")
        .and_then(Value::as_str)
        .ok_or_else(|| bad(format!("a line names no op: {l}")))?;
    Ok(Line {
        on: on.to_owned(),
        when: v
            .get("when")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default(),
        frames: v
            .get("frames")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        raw: v.get("raw").and_then(Value::as_str).map(str::to_owned),
        after: v.get("after").and_then(Value::as_str).map(str::to_owned),
        takes: v.get("takes").and_then(Value::as_bool).unwrap_or(false),
        repeat: v.get("repeat").and_then(Value::as_bool).unwrap_or(false),
        used: false,
    })
}

/// The engine, serving until dropped: then its socket goes and every connection is hung up on.
pub struct FakeEngine {
    shared: Arc<Mutex<Shared>>,
    socket: PathBuf,
    /// Held as a daemon holds it.
    held: File,
}

impl std::fmt::Debug for FakeEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeEngine")
            .field("socket", &self.socket)
            .finish_non_exhaustive()
    }
}

impl FakeEngine {
    /// Serves `script` at `run/engine.sock`, with `run/docker.sock` a second name for it.
    ///
    /// # Errors
    /// A script that does not read, or a socket that cannot be made.
    pub fn start(run: &Path, script: &str) -> io::Result<FakeEngine> {
        let (hello, script) = parse(script)?;
        std::fs::create_dir_all(run)?;
        let lock_file = File::create(run.join(crate::dirs::DAEMON_LOCK))?;
        // One that has just gone may hold it a moment longer: a program another test starts has a copy of every open file
        // until it runs.
        let since = std::time::Instant::now();
        while lock_file.try_lock().is_err() {
            if since.elapsed() > std::time::Duration::from_secs(2) {
                return Err(bad("another engine holds this run directory".to_owned()));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let socket = run.join(crate::dirs::CONTROL_SOCKET);
        let listener = LocalListener::bind(&socket)?;
        let docker = run.join(crate::dirs::DOCKER_SOCKET);
        let _ = std::fs::remove_file(&docker);
        std::os::unix::fs::symlink(crate::dirs::CONTROL_SOCKET, docker)?;
        let shared = Arc::new(Mutex::new(Shared {
            script,
            ..Shared::default()
        }));
        let accepting = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("fake-engine".into())
            .spawn(move || {
                while let Ok(conn) = listener.accept() {
                    if lock(&accepting).gone {
                        return;
                    }
                    // Kept until it has been served, for `hang_up`.
                    let Ok(kept) = conn.try_clone() else {
                        continue;
                    };
                    let kept = Arc::new(kept);
                    lock(&accepting).conns.push(Arc::clone(&kept));
                    let (shared, hello) = (Arc::clone(&accepting), hello.clone());
                    let _ = std::thread::Builder::new()
                        .name("fake-engine conn".into())
                        .spawn(move || {
                            // A connection served to its end is closed, as a real engine closes it: a stream whose
                            // peer sent what is not a request (bytes typed into a shell) ends there.
                            serve(conn, &shared, &hello);
                            let _ = kept.shutdown(Shutdown::Both);
                            lock(&shared).conns.retain(|c| !Arc::ptr_eq(c, &kept));
                        });
                }
            })?;
        Ok(FakeEngine {
            shared,
            socket,
            held: lock_file,
        })
    }

    /// [`FakeEngine::start`] with the script in `file`.
    ///
    /// # Errors
    /// As [`FakeEngine::start`], and a file that cannot be read.
    pub fn from_file(run: &Path, file: &Path) -> io::Result<FakeEngine> {
        let text = std::fs::read_to_string(file)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", file.display())))?;
        FakeEngine::start(run, &text)
    }

    /// The socket it serves.
    #[must_use]
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Each request line received, in order.
    #[must_use]
    pub fn seen(&self) -> Vec<String> {
        lock(&self.shared).seen.clone()
    }

    /// All that was sent into the last stream whose script line takes it.
    #[must_use]
    pub fn taken(&self) -> Vec<u8> {
        lock(&self.shared).taken.clone()
    }

    /// The ops asked for, in order (`engine.status`, `events`, …).
    #[must_use]
    pub fn ops(&self) -> Vec<String> {
        lock(&self.shared)
            .seen
            .iter()
            .filter_map(|l| {
                serde_json::from_str::<Value>(l)
                    .ok()?
                    .get("op")?
                    .as_str()
                    .map(str::to_owned)
            })
            .collect()
    }

    /// How many streams of `op` are open.
    #[must_use]
    pub fn open(&self, op: &str) -> usize {
        lock(&self.shared)
            .open
            .iter()
            .filter(|o| o.op == op)
            .count()
    }

    /// Sends `frame` (without its id) to every open stream of `op`, as an engine does when something happens;
    /// how many streams took it. A stream whose client has gone is forgotten.
    pub fn push(&self, op: &str, frame: &Value) -> usize {
        let mut shared = lock(&self.shared);
        let mut sent = 0;
        shared.open.retain_mut(|o| {
            if o.op != op {
                return true;
            }
            let mut f = frame.clone();
            if let Some(map) = f.as_object_mut() {
                map.insert("id".to_owned(), o.id.clone());
            }
            let ok = writeln!(o.out, "{f}").is_ok();
            sent += usize::from(ok);
            ok
        });
        sent
    }

    /// From now on every request for `op` (`hello`: every new connection) is taken and not answered, as by an engine that is busy with it, until
    /// [`FakeEngine::let_go`]. Other connections are served meanwhile.
    pub fn hold(&self, op: &str) {
        lock(&self.shared).held.insert(op.to_owned());
    }

    /// The requests for `op` are answered again, those that wait too.
    pub fn let_go(&self, op: &str) {
        lock(&self.shared).held.remove(op);
    }

    /// Hangs up on every connection there is, as an engine that restarts does; new ones are served.
    pub fn hang_up(&self) {
        let mut shared = lock(&self.shared);
        for c in shared.conns.drain(..) {
            let _ = c.shutdown(Shutdown::Both);
        }
        shared.open.clear();
    }

    /// Puts a script line before the others, so the next request for its op gets this answer: what the engine
    /// holds has changed.
    ///
    /// # Errors
    /// A line that does not read.
    pub fn answer(&self, script_line: &str) -> io::Result<()> {
        let l = line(script_line)?;
        lock(&self.shared).script.insert(0, l);
        Ok(())
    }
}

impl Drop for FakeEngine {
    fn drop(&mut self) {
        let mut shared = lock(&self.shared);
        shared.gone = true;
        drop(shared);
        self.hang_up();
        // Wake the accept loop so it sees the engine has gone, while there is still a file to reach it by: a loop that is
        // not woken keeps its socket open until the test program ends.
        let _ = LocalStream::connect(&self.socket);
        let _ = std::fs::remove_file(&self.socket);
        // In so many words: a program that another test starts at this moment has a copy of the open file until it runs.
        let _ = self.held.unlock();
    }
}

fn fits(l: &Line, req: &Value) -> bool {
    l.when
        .iter()
        .all(|(k, want)| req.get(k).unwrap_or(&Value::Null) == want)
}

/// The frames the script has for `req`, used up unless they repeat.
fn answer(shared: &Mutex<Shared>, op: &str, req: &Value) -> Vec<Value> {
    let mut s = lock(shared);
    match s
        .script
        .iter_mut()
        .find(|l| l.on == op && (l.repeat || !l.used) && fits(l, req))
    {
        Some(l) => {
            l.used = true;
            l.frames.clone()
        }
        None => vec![serde_json::json!({"err": {
            "code": "internal", "message": format!("the fixture has no answer for {op}"),
        }})],
    }
}

fn serve(conn: LocalStream, shared: &Mutex<Shared>, hello: &str) {
    let Ok(mut out) = conn.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(conn);
    let mut text = String::new();
    if reader.read_line(&mut text).unwrap_or(0) == 0 {
        return;
    }
    if let Some((head, after, body)) = docker(shared, &text) {
        // The client is answered at once; the connection stays until it leaves, as events' does.
        let _ = out.write_all(head.as_bytes());
        while after.as_deref().is_some_and(|op| !asked(shared, op)) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = out.write_all(body.as_bytes());
        while reader.read_line(&mut text).unwrap_or(0) > 0 {}
        return;
    }
    while waits(shared, "hello") {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    if writeln!(out, "{hello}").is_err() {
        return;
    }
    if streamed(shared, &text, (&mut reader, &mut out)) {
        return;
    }
    loop {
        text.clear();
        if reader.read_line(&mut text).unwrap_or(0) == 0 {
            return;
        }
        lock(shared).seen.push(text.trim_end().to_owned());
        let Ok(req) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let op = req
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if op == "cancel" {
            let of = req.get("target").cloned().unwrap_or(Value::Null);
            lock(shared).open.retain(|o| o.id != of);
            continue;
        }
        while waits(shared, &op) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let frames = answer(shared, &op, &req);
        // A stream begins with `ok`; it stays open unless its frames end it.
        let begins = frames.first().is_some_and(|f| f.get("ok").is_some());
        let over = frames
            .last()
            .is_some_and(|f| f.get("end").is_some() || f.get("err").is_some());
        let streams = begins && !over && is_stream(&op);
        for mut f in frames {
            if let Some(map) = f.as_object_mut() {
                map.insert("id".to_owned(), id.clone());
            }
            if writeln!(out, "{f}").is_err() {
                return;
            }
        }
        if streams && let Ok(kept) = out.try_clone() {
            lock(shared).open.push(Open { op, id, out: kept });
        }
    }
}

/// A stream connection served to its end, if `hello` asks for one that a script line has.
fn streamed(
    shared: &Mutex<Shared>,
    hello: &str,
    (from, to): (&mut impl Read, &mut LocalStream),
) -> bool {
    let Some((bytes, takes)) = stream_bytes(shared, hello) else {
        return false;
    };
    if takes {
        let mut all = Vec::new();
        let _ = from.read_to_end(&mut all);
        lock(shared).taken = all;
    }
    let _ = to.write_all(&bytes);
    true
}

/// Whether the answer to an `op` is kept back ([`FakeEngine::hold`]).
fn waits(shared: &Mutex<Shared>, op: &str) -> bool {
    let s = lock(shared);
    !s.gone && s.held.contains(op)
}

/// Whether `op` was asked for, or the engine has gone.
fn asked(shared: &Mutex<Shared>, op: &str) -> bool {
    let s = lock(shared);
    let of = |l: &String| {
        serde_json::from_str::<Value>(l).is_ok_and(|r| r.get("op").is_some_and(|o| o == op))
    };
    s.gone || s.seen.iter().any(of)
}

/// The answer to a request of Docker's API: its head, and its body with the op that has to be asked for first (`"after"`), when a script line has one for its path:
/// `{"on": "docker", "when": {"path": "/events"}, "frames": [{…}, …]}`, each frame a line of the body, for a path that has
/// that in it.
fn docker(shared: &Mutex<Shared>, request: &str) -> Option<(String, Option<String>, String)> {
    let path = request.split_ascii_whitespace().nth(1)?;
    let mut s = lock(shared);
    let has = |l: &Line| {
        let of = l.when.get("path").and_then(Value::as_str);
        l.on == "docker" && of.is_some_and(|of| path.contains(of))
    };
    let l = s
        .script
        .iter_mut()
        .find(|l| (l.repeat || !l.used) && has(l))?;
    l.used = true;
    let body: String = l.frames.iter().map(|f| format!("{f}\n")).collect();
    // In chunks with no end: what follows the first is waited for.
    let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
    let over = match path.contains("/events") {
        true => "",
        false => "0\r\n\r\n",
    };
    let body = match body.is_empty() {
        true => String::new(),
        false => format!("{:x}\r\n{body}\r\n", body.len()),
    };
    Some((head.to_owned(), l.after.clone(), body + over))
}

/// What a stream connection carries, when its hello names a ticket a script line has bytes for:
/// `{"on": "stream", "when": {"stream": "T1"}, "raw": "text"}` as it is, or `"frames": [[1, "out\n"], [2, "err\n"]]`
/// in Docker's frames (a byte for which, three zeros, a big-endian length). The connection is closed after them. With
/// `"takes": true` what is sent into it is read to its end first, and kept ([`FakeEngine::taken`]).
fn stream_bytes(shared: &Mutex<Shared>, hello: &str) -> Option<(Vec<u8>, bool)> {
    let hello: Value = serde_json::from_str(hello).ok()?;
    let req = hello.get("hello")?;
    req.get("stream")?;
    let mut s = lock(shared);
    let l = s
        .script
        .iter_mut()
        .find(|l| l.on == "stream" && (l.repeat || !l.used) && fits(l, req))?;
    l.used = true;
    let mut out = Vec::new();
    if let Some(raw) = l.raw.as_deref() {
        out.extend_from_slice(raw.as_bytes());
    }
    for f in &l.frames {
        let which = f.get(0).and_then(Value::as_u64).unwrap_or(1);
        let body = f.get(1).and_then(Value::as_str).unwrap_or_default();
        out.push(u8::try_from(which).unwrap_or(1));
        out.extend_from_slice(&[0, 0, 0]);
        out.extend_from_slice(&u32::try_from(body.len()).unwrap_or(0).to_be_bytes());
        out.extend_from_slice(body.as_bytes());
    }
    Some((out, l.takes))
}

/// The ops that answer with a stream.
fn is_stream(op: &str) -> bool {
    matches!(op, "events" | "stats" | "container.logs" | "image.pull")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Client, StreamTicket};
    use std::io::Read;

    #[test]
    fn one_that_is_gone_runs_no_more_whoever_has_a_copy_of_its_lock() {
        let dir = tempfile::tempdir().unwrap();
        let hello = r#"{"hello": {"proto": 1, "version": "0.1.2"}}"#;
        let engine = FakeEngine::start(dir.path(), hello).unwrap();
        let socket = engine.socket.clone();
        let copy = engine.held.try_clone().unwrap();
        assert!(crate::daemon_runs(&socket));
        drop(engine);
        assert!(!crate::daemon_runs(&socket));
        drop(copy);
    }

    /// macOS sleeps through an end only in a read, and a socket set not to block fails a plain read that finds nothing: what
    /// `open` gives waits elsewhere, both for more and for the end.
    #[test]
    fn a_stream_waits_for_the_engine_but_never_in_the_read() {
        let dir = tempfile::tempdir().unwrap();
        let hello = r#"{"hello": {"proto": 1, "version": "0.1.2"}}"#;
        let engine = FakeEngine::start(dir.path(), hello).unwrap();
        let client = Client::connect(engine.socket()).unwrap();
        // With no script line for the ticket the engine holds the stream open until it hears its end.
        let mut stream = client.open(&StreamTicket("T1".into())).unwrap();
        rustix::io::ioctl_fionbio(&stream, true).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(50));
                engine.hang_up();
            });
            assert_eq!(stream.read(&mut [0u8; 8]).unwrap(), 0);
        });
    }

    /// The reader shuts its side while the engine closes: a program asked its version does just that. With a script line
    /// for the ticket the engine ends the stream; without one it waits for the reader's half-close and then ends it.
    #[test]
    fn a_stream_ends_when_both_sides_close_at_once() {
        both_sides_close("T1");
        both_sides_close("T2");
    }

    fn both_sides_close(ticket: &str) {
        let dir = tempfile::tempdir().unwrap();
        let script = r#"{"hello": {}}
{"on": "stream", "when": {"stream": "T1"}, "frames": [[1, "psql 18\n"]], "repeat": true}"#;
        let engine = FakeEngine::start(dir.path(), script).unwrap();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    for round in 0..1500 {
                        let mut c = LocalStream::connect(engine.socket()).unwrap();
                        c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
                        writeln!(c, r#"{{"hello": {{"stream": "{ticket}"}}}}"#).unwrap();
                        c.read_exact(&mut [0u8; 1]).unwrap();
                        let _ = c.shutdown(Shutdown::Write);
                        let ended = c.read_to_end(&mut Vec::new());
                        assert!(
                            ended.is_ok(),
                            "round {round}: the stream never ended: {ended:?}"
                        );
                    }
                });
            }
        });
    }
}
