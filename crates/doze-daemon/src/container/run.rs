//! `doze __container --socket S --container NAME`: one awake container of a stack, as the process the
//! stack's engine runs for it. It starts the container, writes its output (stdout to stdout, stderr to stderr, so
//! the stack's log holds it), and when asked to stop (SIGTERM) puts the container to sleep in the engine and exits 0:
//! it then reads `asleep` in every list (`running` to Docker clients), as the stack says it, not `exited`. An engine
//! older than `container.sleep` has it stopped instead. How long it then gets is the container's own, which the engine
//! knows: none is named here.
//! When the container ends by itself it exits with the container's code, so the engine sees a crash as a crash. One
//! stopped by someone (`docker stop`: the engine says who) did not crash: the process waits to be stopped, which the
//! stack's daemon does as it follows the engine (`truth.rs`), and ends as a sleep does. With no engine any more it ends by
//! itself, as one whose container ran does: that daemon may be gone too.
//!
//! It holds its connections for its output (`follow.rs`) and asks for more only when that ends: idle, it waits in a read.

use super::engine;
use super::follow::Follower;
use super::output::Cursor;
use super::ready::now_ms;
use doze_containers_proto::ErrorCode;
use doze_containers_proto::control::{Answer, Op};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How long an engine may take to answer the hello before a stop or a sleep. Nothing was asked for by then, so no container's
/// own stop time is made shorter; once it has answered it has as long as it needs.
const ANSWERS_WITHIN: std::time::Duration = std::time::Duration::from_secs(10);

/// The word `doze` is run with for it.
pub const ARG: &str = "__container";

/// The arguments after the program for container `name`.
pub fn args(socket: &Path, name: &str) -> Vec<String> {
    vec![
        ARG.into(),
        "--socket".into(),
        socket.to_string_lossy().into_owned(),
        "--container".into(),
        name.into(),
    ]
}

#[derive(Debug, PartialEq, Eq)]
struct Args {
    socket: PathBuf,
    container: String,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut out = Args {
        socket: PathBuf::new(),
        container: String::new(),
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
        match a.as_str() {
            "--socket" => out.socket = PathBuf::from(v),
            "--container" => out.container.clone_from(v),
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    if out.socket.as_os_str().is_empty() || out.container.is_empty() {
        return Err("usage: doze __container --socket PATH --container NAME".into());
    }
    Ok(out)
}

/// Runs it; the exit code.
pub fn main(args: &[String]) -> u8 {
    let a = match parse(args) {
        Ok(a) => a,
        Err(e) => {
            crate::say::line(format_args!("doze __container: {e}"));
            return 2;
        }
    };
    match run(a) {
        Ok(code) => code,
        Err(e) => {
            crate::say::line(format_args!("doze: container: {e}"));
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
    let (from, started) = start(&a.socket, &a.container)?;
    let output = Follower::new(&a.socket, &a.container, from, say);
    let (tx, rx) = std::sync::mpsc::channel();
    let follower = Arc::new(output);
    let output = Arc::clone(&follower);
    std::thread::spawn(move || {
        // One stopped by someone did not end by itself: no exit is said (the stack would read it as a crash), and the
        // stop the stack's daemon sends ends the process, as a sleep's does; or the engine's end, which that daemon follows.
        let ended = follower.follow().transpose();
        let ended = ended.or_else(|| follower.until_no_engine().map(Err));
        if let Some(ended) = ended {
            let _ = tx.send(ended);
            let _ = (&poke).write_all(&[0]);
        }
    });
    let mut byte = [0u8; 1];
    let _ = woken.read(&mut byte);
    match rx.try_recv() {
        Ok(ended) => ended,
        Err(_) => {
            sleep_since(&a.socket, &a.container, started)?;
            output.finish();
            Ok(0)
        }
    }
}

/// Output of the container as this process's own: stderr's (2) to stderr, the rest to stdout.
fn say(stream: u8, text: &[u8]) {
    let text = &*super::ready_words::line_without_command(text);
    fn all(mut to: impl Write, text: &[u8]) {
        let _ = to.write_all(text).and_then(|()| to.flush());
    }
    if stream == 2 {
        all(std::io::stderr(), text);
    } else {
        all(std::io::stdout(), text);
    }
}

/// Starts it; where its output of this start begins, and when it began. One that runs already (a connection to its port woke it, or an
/// engine that came back kept it) began some time ago.
fn start(socket: &Path, name: &str) -> Result<(Cursor, Option<u64>), String> {
    let mut c = engine::connect(socket)?;
    let (view, taken_up) = match c.call(Op::ContainerStart {
        container: name.to_owned(),
    }) {
        Ok(Answer::Container(v)) => (Some(*v), false),
        Ok(_) => (engine::inspect(&mut c, name)?, false),
        Err(f) if f.code == ErrorCode::Unchanged => (engine::inspect(&mut c, name)?, true),
        Err(f) => {
            let why = engine::said(&format!("starting {name}"), &f);
            return Err(super::mounted::how_again(why, name));
        }
    };
    let started = view.and_then(|v| v.started_ms);
    let from = Cursor::at_start(started.unwrap_or_else(now_ms), taken_up);
    Ok((from, started))
}

/// Asleep in the engine: its process ended, its ports kept, the next start wakes it. One asleep already, or no
/// longer running, is left as it is; an engine that does not know the op has it stopped.
#[cfg(test)]
pub(super) fn sleep_it(socket: &Path, name: &str) -> Result<(), String> {
    sleep_since(socket, name, None)
}

/// [`sleep_it`] for one that began at `started`: not in its first moments, in which it would not hear it.
pub(super) fn sleep_since(socket: &Path, name: &str, started: Option<u64>) -> Result<(), String> {
    let mut c = engine::connect_greeted(socket, ANSWERS_WITHIN)?;
    super::first_moments::over_since(&mut c, name, started);
    match c.call(Op::ContainerSleep {
        container: name.to_owned(),
        if_unused: false,
    }) {
        Ok(_) => Ok(()),
        Err(f) if unknown_op(&f) => stop_it(socket, name),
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

fn stop_it(socket: &Path, name: &str) -> Result<(), String> {
    let mut c = engine::connect_greeted(socket, ANSWERS_WITHIN)?;
    match c.call(Op::ContainerStop {
        container: name.to_owned(),
        grace_secs: None,
    }) {
        Ok(_) => Ok(()),
        Err(f) if matches!(f.code, ErrorCode::Unchanged | ErrorCode::NotFound) => Ok(()),
        Err(f) => Err(engine::said(&format!("stopping {name}"), &f)),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// An engine that hangs takes the connection and never says hello: doze's process beside the container goes on, long
    /// before its own time is over. (What is asked after the hello has no limit: the client's
    /// `a_limit_on_the_hello_does_not_reach_what_is_asked_after_it`.)
    #[cfg(unix)]
    #[test]
    fn an_engine_that_never_says_hello_is_not_waited_for() {
        let dir = std::env::temp_dir().join(format!("dz-hello-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("s");
        let _engine = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let since = std::time::Instant::now();
        let why = sleep_it(&socket, "shop-db").unwrap_err();
        assert!(why.contains("it said nothing for 10s"), "{why}");
        assert!(since.elapsed() < ANSWERS_WITHIN * 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn its_arguments_read_back() {
        let a = args(Path::new("/r/engine.sock"), "shop-search");
        assert_eq!(a.first().map(String::as_str), Some(ARG));
        let parsed = parse(a.get(1..).unwrap()).unwrap();
        assert_eq!(
            parsed,
            Args {
                socket: "/r/engine.sock".into(),
                container: "shop-search".into(),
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
}
