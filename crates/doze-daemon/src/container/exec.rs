//! A shell command run inside a stack's container, to its end or to its limit (`crate::share`: how one stack's part of a
//! shared container is made and deleted).
//!
//! What the command is given travels as the exec's environment, and never in its text or its arguments: those are what a
//! process list and `docker exec inspect` show.
//!
//! The engine has no way to end an exec, and one outlives the client that started it. So the command runs under a few
//! lines of shell ([`UNDER`]) that hold this side's end of the stream: once it closes, because the limit has passed, or
//! because this daemon is gone, the command and everything it started is killed. The same lines say with which code the
//! command ended ([`ENDED`]), after its last output; a stream that ends without them was cut off.

use super::engine;
use crate::share::inside::{Ended, Tail};
use doze_containers_proto::control::{Answer, ContainerPhase, Exec, Op};
use std::io::Read;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

/// `$1` is the command. It gets a process group of its own where the image has `setsid`, so that all it started ends with
/// it, and no standard input: that is the stream, which a second shell reads until it closes.
const UNDER: &str = r#"exec 3<&0 </dev/null
if command -v setsid >/dev/null 2>&1; then
  setsid /bin/sh -c "$1" 3<&- &
  p=$!; g=-$p
else
  /bin/sh -c "$1" 3<&- &
  p=$!; g=$p
fi
{ read -r _ <&3; kill -s KILL -- "$g" || kill -s KILL "$p"; } >/dev/null 2>&1 &
w=$!
exec 3<&-
wait "$p" 2>/dev/null
c=$?
kill "$w" 2>/dev/null
printf '\n%s %s\n' "$2" "$c"
"#;

/// The word before the exit code, on a line of its own.
const ENDED: &str = "doze-command-ended";

/// Runs `command` in `container` with `/bin/sh`, as the container's own user, with `env` (`NAME=value`) after the
/// container's own; at `limit` it is killed. It blocks until nothing of it runs any more.
///
/// # Errors
/// How it ended, when that is not with code 0.
pub fn run(
    socket: &Path,
    container: &str,
    command: &str,
    env: Vec<String>,
    limit: Duration,
) -> Result<(), Ended> {
    let mut c = engine::connect(socket).map_err(Ended::Cut)?;
    // An exec wakes a container that is asleep, and this one is awake or its stack does not want it to be.
    match engine::inspect(&mut c, container).map_err(Ended::Cut)? {
        Some(v) if matches!(v.phase, ContainerPhase::Running | ContainerPhase::Dozing) => {}
        _ => return Err(Ended::Cut("it does not run".into())),
    }
    let argv = ["/bin/sh", "-c", UNDER, "doze", command, ENDED];
    let op = Op::ContainerExec(Box::new(Exec {
        container: container.to_owned(),
        argv: argv.map(str::to_owned).to_vec(),
        env,
        user: None,
        working_dir: None,
        tty: false,
    }));
    let ticket = match c.call(op) {
        Ok(Answer::Stream(t)) => t,
        Ok(_) => {
            return Err(Ended::Cut(
                "the engine answered container.exec with something else".into(),
            ));
        }
        Err(f) => return Err(Ended::Cut(engine::said("running a command in it", &f))),
    };
    // It starts when its stream is opened.
    let stream = c
        .open(&ticket)
        .map_err(|e| Ended::Cut(format!("running a command in it: {e}")))?;
    read(stream, limit)
}

/// Reads what the command says until it says how it ended.
fn read(mut stream: UnixStream, limit: Duration) -> Result<(), Ended> {
    let mut out = Output::default();
    let mut until = Some(Instant::now() + limit);
    let mut buf = vec![0u8; 16 << 10];
    loop {
        let left = until.map(|t| t.saturating_duration_since(Instant::now()));
        if left.is_some_and(|l| l.is_zero()) {
            // This side of the stream closes, and it is killed; the stream's end says that it is gone.
            until = None;
            let _ = stream.shutdown(Shutdown::Write);
            continue;
        }
        if stream.set_read_timeout(left).is_err() {
            return Err(Ended::Cut("its output could not be waited for".into()));
        }
        let n = match stream.read(&mut buf) {
            Ok(0) => {
                return Err(match until {
                    None => Ended::Late { said: out.said() },
                    Some(_) => Ended::Cut("it was cut off".into()),
                });
            }
            Ok(n) => n,
            Err(e) if waiting(&e) => continue,
            Err(e) => return Err(Ended::Cut(format!("it was cut off: {e}"))),
        };
        let Some(code) = out.took(buf.get(..n).unwrap_or_default()) else {
            continue;
        };
        let said = out.said();
        return match code {
            _ if until.is_none() => Err(Ended::Late { said }),
            0 => Ok(()),
            code => Err(Ended::Code { code, said }),
        };
    }
}

fn waiting(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
    matches!(e.kind(), Interrupted | TimedOut | WouldBlock)
}

/// The command's output so far: the end of it, for a failure.
#[derive(Default)]
struct Output {
    /// Bytes not yet a whole frame.
    held: Vec<u8>,
    /// The line of standard output being written.
    line: Vec<u8>,
    stdout: Tail,
    /// Kept apart: a line of the one that the other cuts in two would hide a password in its halves.
    stderr: Tail,
}

impl Output {
    /// Takes `got`; the exit code once it is said.
    fn took(&mut self, got: &[u8]) -> Option<i32> {
        self.held.extend_from_slice(got);
        while let Some((which, body, used)) = super::run::frame(&self.held) {
            let body = body.to_vec();
            self.held.drain(..used);
            let code = if which == 2 {
                self.stderr.push(&body);
                None
            } else {
                self.stdout(&body)
            };
            if code.is_some() {
                return code;
            }
        }
        None
    }

    fn stdout(&mut self, body: &[u8]) -> Option<i32> {
        for b in body {
            if *b != b'\n' {
                // A line this long is not the one looked for; one byte too many, and the tail leaves it out.
                if self.line.len() <= Tail::MOST {
                    self.line.push(*b);
                }
                continue;
            }
            let line = std::mem::take(&mut self.line);
            if let Some(code) = ended(&line) {
                return Some(code);
            }
            self.stdout.push(&line);
            self.stdout.push(b"\n");
        }
        None
    }

    /// What it said on standard error; what it said on standard output when that is nothing.
    fn said(&mut self) -> String {
        let line = std::mem::take(&mut self.line);
        self.stdout.push(&line);
        let errors = self.stderr.text();
        if errors.trim().is_empty() {
            self.stdout.text()
        } else {
            errors
        }
    }
}

/// The code in a line that says how the command ended.
fn ended(line: &[u8]) -> Option<i32> {
    let line = std::str::from_utf8(line).ok()?;
    line.strip_prefix(ENDED)?.strip_prefix(' ')?.parse().ok()
}

#[cfg(test)]
#[path = "exec_tests.rs"]
mod tests;
