//! `doze __container --socket S --container NAME --grace N`: one awake container of a stack, as the process the
//! stack's engine runs for it. It starts the container, writes its output (stdout to stdout, stderr to stderr, so
//! the stack's log holds it), and when asked to stop (SIGTERM) puts the container to sleep in the engine and exits 0:
//! it then reads `asleep` in every list (`running` to Docker clients), as the stack says it, not `exited`. An engine
//! older than `container.sleep` has it stopped instead, within the grace.
//! When the container ends by itself it exits with the container's code, so the engine sees a crash as a crash. One
//! stopped by someone (`docker stop`: the engine says who) did not crash: the process waits to be stopped, which the
//! stack's daemon does as it follows the engine (`truth.rs`), and ends as a sleep does.
//!
//! It holds one connection for its output and makes a call only at start and stop: idle, it waits in a read.

use super::engine;
use doze_containers_proto::ErrorCode;
use doze_containers_proto::control::{Answer, ContainerPhase, Op};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The word `doze` is run with for it.
pub const ARG: &str = "__container";

/// What the engine does when the output ends but the container still runs (the engine went away): look again.
const AGAIN: Duration = Duration::from_secs(1);
/// How long an engine that went away (restarted: it takes its running VM and containers up again) is waited for before
/// this process gives up on its container. Giving up left the container running with no process of the stack's, so
/// the stack read it asleep while the engine had it awake; the stack's daemon now takes such a one up again too.
const PATIENCE: Duration = Duration::from_secs(120);

/// The arguments after the program for container `name`.
pub fn args(socket: &Path, name: &str, grace: u32) -> Vec<String> {
    vec![
        ARG.into(),
        "--socket".into(),
        socket.to_string_lossy().into_owned(),
        "--container".into(),
        name.into(),
        "--grace".into(),
        grace.to_string(),
    ]
}

#[derive(Debug, PartialEq, Eq)]
struct Args {
    socket: PathBuf,
    container: String,
    grace: u32,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut out = Args {
        socket: PathBuf::new(),
        container: String::new(),
        grace: super::STOP_GRACE_SECS,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
        match a.as_str() {
            "--socket" => out.socket = PathBuf::from(v),
            "--container" => out.container.clone_from(v),
            "--grace" => {
                out.grace = v
                    .parse()
                    .map_err(|_| format!("--grace {v}: not a number"))?
            }
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    if out.socket.as_os_str().is_empty() || out.container.is_empty() {
        return Err(
            "usage: doze __container --socket PATH --container NAME [--grace SECONDS]".into(),
        );
    }
    Ok(out)
}

/// Runs it; the exit code.
#[allow(clippy::print_stderr)] // WHY: its stderr is the container's log in the stack
pub fn main(args: &[String]) -> u8 {
    let a = match parse(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("doze __container: {e}");
            return 2;
        }
    };
    match run(a) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("doze: container: {e}");
            1
        }
    }
}

/// Two threads and no runtime: this one waits in a read for a stop signal (written to a socket pair by the
/// handler signal-hook installs) or for the output thread to say the container ended; the other copies the output.
fn run(a: Args) -> Result<u8, String> {
    use signal_hook::consts::{SIGINT, SIGTERM};
    use std::os::unix::net::UnixStream;
    // Before anything can be asked to stop: a stop that comes at once is still a graceful one.
    let (mut woken, poke) = UnixStream::pair().map_err(|e| format!("a socket pair: {e}"))?;
    for sig in [SIGTERM, SIGINT] {
        let w = poke.try_clone().map_err(|e| e.to_string())?;
        signal_hook::low_level::pipe::register(sig, w)
            .map_err(|e| format!("the stop handlers: {e}"))?;
    }
    start(&a.socket, &a.container)?;
    let (tx, rx) = std::sync::mpsc::channel();
    let (socket, name) = (a.socket.clone(), a.container.clone());
    std::thread::spawn(move || {
        let _ = tx.send(follow(&socket, &name));
        let _ = (&poke).write_all(&[0]);
    });
    let mut byte = [0u8; 1];
    let _ = woken.read(&mut byte);
    match rx.try_recv() {
        Ok(ended) => ended,
        Err(_) => {
            sleep_it(&a.socket, &a.container, a.grace)?;
            Ok(0)
        }
    }
}

fn start(socket: &Path, name: &str) -> Result<(), String> {
    let mut c = engine::connect(socket)?;
    match c.call(Op::ContainerStart {
        container: name.to_owned(),
    }) {
        Ok(_) => Ok(()),
        Err(f) if f.code == ErrorCode::Unchanged => Ok(()),
        Err(f) => Err(engine::said(&format!("starting {name}"), &f)),
    }
}

/// Asleep in the engine: its process ended, its ports kept, the next start wakes it. One asleep already, or no
/// longer running, is left as it is; an engine that does not know the op has it stopped.
pub(super) fn sleep_it(socket: &Path, name: &str, grace: u32) -> Result<(), String> {
    let mut c = engine::connect(socket)?;
    match c.call(Op::ContainerSleep {
        container: name.to_owned(),
    }) {
        Ok(_) => Ok(()),
        Err(f) if unknown_op(&f) => stop_it(socket, name, grace),
        Err(f)
            if matches!(
                f.code,
                ErrorCode::Unchanged | ErrorCode::NotFound | ErrorCode::Conflict
            ) =>
        {
            Ok(())
        }
        Err(f) => Err(engine::said(&format!("putting {name} to sleep"), &f)),
    }
}

/// An engine's refusal of `container.sleep` as an op it cannot read (one from before it).
fn unknown_op(f: &doze_containers_proto::Fault) -> bool {
    f.code == ErrorCode::Invalid && f.message.contains("container.sleep")
}

fn stop_it(socket: &Path, name: &str, grace: u32) -> Result<(), String> {
    let mut c = engine::connect(socket)?;
    match c.call(Op::ContainerStop {
        container: name.to_owned(),
        grace_secs: Some(grace),
    }) {
        Ok(_) => Ok(()),
        Err(f) if matches!(f.code, ErrorCode::Unchanged | ErrorCode::NotFound) => Ok(()),
        Err(f) => Err(engine::said(&format!("stopping {name}"), &f)),
    }
}

/// Stopped by someone, not by itself: no exit is said (the stack would read it as a crash); the stop the stack's daemon
/// sends ends the process, as a sleep's does. This thread waits for nothing more.
fn stopped_by_someone() -> ! {
    loop {
        std::thread::park();
    }
}

/// Its output, until it ends; then its exit code (a code past 255 is 1, as a shell has it).
fn follow(socket: &Path, name: &str) -> Result<u8, String> {
    loop {
        let mut c = patiently(socket)?;
        let tty = match engine::inspect(&mut c, name)? {
            Some(v) => v.request.tty,
            None => return Err(format!("{name} is gone")),
        };
        let op = Op::ContainerLogs {
            container: name.to_owned(),
            follow: true,
            tail: Some(0),
            timestamps: false,
        };
        if let Answer::Stream(ticket) = c.call(op).map_err(|f| engine::said("its output", &f))?
            && let Ok(s) = c.open(&ticket)
        {
            copy(s, !tty);
        }
        match engine::inspect(&mut c, name)? {
            Some(v) if !matches!(v.phase, ContainerPhase::Exited | ContainerPhase::Created) => {
                std::thread::sleep(AGAIN);
            }
            Some(v) if v.stopped_by.is_some() => stopped_by_someone(),
            Some(v) => return Ok(v.exit_code.and_then(|c| u8::try_from(c).ok()).unwrap_or(1)),
            None => return Err(format!("{name} is gone")),
        }
    }
}

/// A connection to the engine, waiting up to [`PATIENCE`] for one that went away to come back.
fn patiently(socket: &Path) -> Result<doze_containers_client::Client, String> {
    let until = std::time::Instant::now() + PATIENCE;
    loop {
        match engine::connect(socket) {
            Ok(c) => return Ok(c),
            Err(e) if std::time::Instant::now() >= until => return Err(e),
            Err(_) => std::thread::sleep(AGAIN),
        }
    }
}

/// The stream to stdout and stderr: as is when it has a terminal, else in Docker's frames (a byte for which, three
/// zeros, a big-endian length).
fn copy(mut from: impl Read, framed: bool) {
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    let mut buf = vec![0u8; 16 << 10];
    let mut held: Vec<u8> = Vec::new();
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        let got = buf.get(..n).unwrap_or_default();
        if !framed {
            let _ = out.write_all(got);
            continue;
        }
        held.extend_from_slice(got);
        while let Some((which, body, used)) = frame(&held) {
            let _ = if which == 2 {
                err.write_all(body)
            } else {
                out.write_all(body)
            };
            held.drain(..used);
        }
    }
}

/// The first whole frame of `b`: its stream, its body, and how many bytes it took.
fn frame(b: &[u8]) -> Option<(u8, &[u8], usize)> {
    let head = b.get(..8)?;
    let len = u32::from_be_bytes([*head.get(4)?, *head.get(5)?, *head.get(6)?, *head.get(7)?]);
    let end = 8usize.checked_add(usize::try_from(len).ok()?)?;
    Some((*head.first()?, b.get(8..end)?, end))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn its_arguments_read_back() {
        let a = args(Path::new("/r/engine.sock"), "shop-search", 7);
        assert_eq!(a.first().map(String::as_str), Some(ARG));
        let parsed = parse(a.get(1..).unwrap()).unwrap();
        assert_eq!(
            parsed,
            Args {
                socket: "/r/engine.sock".into(),
                container: "shop-search".into(),
                grace: 7
            }
        );
        assert!(parse(&["--socket".into()]).is_err());
        assert!(parse(&[]).is_err());
    }

    #[test]
    fn only_an_engine_that_cannot_read_the_op_is_asked_to_stop_instead() {
        use doze_containers_proto::Fault;
        let old: Result<doze_containers_proto::control::Request, Fault> =
            doze_containers_proto::wire::decode(
                br#"{"id":1,"op":"container.sleep","container":"c"}"#,
            );
        // What an engine from before the op answers, as its own decoder would have it.
        let said = Fault::new(
            ErrorCode::Invalid,
            "a frame that does not parse: unknown variant `container.sleep`, expected one of …",
        );
        assert!(old.is_ok(), "this side reads it");
        assert!(unknown_op(&said));
        assert!(!unknown_op(&Fault::new(
            ErrorCode::Invalid,
            "the grace is too long"
        )));
        assert!(!unknown_op(&Fault::new(
            ErrorCode::Conflict,
            "container.sleep: not running"
        )));
    }

    #[test]
    fn frames_are_split_whole_and_only_whole() {
        let mut b = vec![1, 0, 0, 0, 0, 0, 0, 3];
        b.extend_from_slice(b"abc");
        b.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0, 2, b'x']);
        let (which, body, used) = frame(&b).unwrap();
        assert_eq!((which, body, used), (1, &b"abc"[..], 11));
        assert!(frame(b.get(11..).unwrap()).is_none(), "half a frame waits");
    }
}
