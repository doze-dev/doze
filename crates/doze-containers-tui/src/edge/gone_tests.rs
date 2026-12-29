//! The whole view on a terminal of its own that goes away, or that takes nothing in: the program is over at once,
//! whatever it was at, and does not read the end of the terminal for ever.
#![allow(clippy::unwrap_used, clippy::panic)]

use super::terminal::{Screen, writing};
use super::*;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Signal, kill_process, setsid};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::Instant;

/// What tells the child below what to be at; without it, it does nothing.
const AT: &str = "DOZE_TUI_TEST_AT";
/// Whether the terminal is the child's own (`SIGHUP` comes when it goes) or only what it reads and writes.
const OWN: &str = "DOZE_TUI_TEST_OWN";
/// The engine's log that the child reads.
const LOG: &str = "DOZE_TUI_TEST_LOG";
/// In how long the program is over, by a clock that also counts how busy the machine is.
const OVER: Duration = Duration::from_secs(2);

/// Not a test of its own: the program the tests below start.
#[test]
fn child_that_runs_the_view() {
    let Ok(at) = std::env::var(AT) else { return };
    if std::env::var(OWN).is_ok() {
        setsid().unwrap();
        rustix::process::ioctl_tiocsctty(io::stdin()).unwrap();
    }
    // As the command that opens the view does, for as long as it runs.
    let _held = io::stdout().lock();
    let log = PathBuf::from(std::env::var(LOG).unwrap());
    let ready = || {
        io::stdout().write_all(b"READY").unwrap();
        io::stdout().flush().unwrap();
    };
    match at.as_str() {
        // Something never gives the terminal's lock back.
        "stuck" => {
            ready();
            std::mem::forget(writing());
        }
        "shell" => Screen::enter().unwrap().lend(|| {
            ready();
            std::thread::sleep(Duration::from_secs(60));
        }),
        "flood" => {
            let mut to = File::options().append(true).open(&log).unwrap();
            std::thread::spawn(move || {
                while to.write_all(&b"a line of a log\n".repeat(64)).is_ok() {
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
        }
        _ => {}
    }
    let done = run(&Options {
        socket: "/nonexistent/doze.sock".into(),
        log,
        inv: Invocation::DZC,
        version: "0".into(),
        color: false,
        zone: None,
        stacks: Stacks {
            ask: Arc::new(|_| Ok(())),
            tell: Arc::new(|_| {}),
        },
    });
    std::process::exit(if done.is_ok() { 7 } else { 8 });
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    /// The other end of the terminal is closed.
    Closed,
    /// The same, after nobody has read what was written to it for a while.
    ClosedFull,
    /// A signal, to a program whose terminal is read.
    Told(Signal),
    /// A signal, to a program whose terminal takes nothing in any more.
    ToldFull(Signal),
}

/// Reads what has been written to the terminal, waiting a moment for something.
fn read_some(mut ours: &File) {
    let mut fds = [PollFd::new(ours, PollFlags::IN)];
    let bound = Timespec::try_from(Duration::from_millis(5)).unwrap();
    if matches!(poll(&mut fds, Some(&bound)), Ok(1..)) {
        let _ = ours.read(&mut [0u8; 4096]);
    }
}

/// The view, `at` something, on a new terminal; and our end of that terminal, which is the only one.
fn started(at: &str, own: bool, log: &std::path::Path) -> (Child, File) {
    let ours = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    rustix::io::fcntl_setfd(&ours, rustix::io::FdFlags::CLOEXEC).unwrap();
    grantpt(&ours).unwrap();
    unlockpt(&ours).unwrap();
    let name = ptsname(&ours, Vec::new()).unwrap();
    let open = || {
        let tty = File::options()
            .read(true)
            .write(true)
            .open(name.to_str().unwrap());
        Stdio::from(tty.unwrap())
    };
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "edge::gone_tests::child_that_runs_the_view",
            "--nocapture",
        ])
        .env(AT, at)
        .env(LOG, log)
        .stdin(open())
        .stdout(open())
        .stderr(Stdio::null());
    if own {
        command.env(OWN, "1");
    }
    // Our copies of its end go with the command: the terminal is gone when `ours` is.
    (command.spawn().unwrap(), File::from(ours))
}

/// How `child` ended, which it has [`OVER`] for; `read` is what it writes to, where that is read.
fn over(child: &mut Child, read: Option<&File>, what: &str) -> ExitStatus {
    let from = Instant::now();
    loop {
        if let Some(ours) = read {
            read_some(ours);
        }
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if from.elapsed() > OVER {
            let id = child.id().to_string();
            let ps = Command::new("ps")
                .args(["-o", "stat,time,wchan", "-p", &id])
                .output();
            let ps = String::from_utf8_lossy(&ps.unwrap().stdout).into_owned();
            let _ = child.kill();
            panic!("{what}: still there after {OVER:?}: {ps}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// One at a time: a child of another test would hold this one's terminal open.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn ended(at: &str, own: bool, how: How) -> ExitStatus {
    let _one = one_at_a_time();
    let what = format!("{at}, own {own}, {how:?}");
    let log = std::env::temp_dir().join(format!(
        "doze-gone-{}-{at}-{own}-{how:?}",
        std::process::id()
    ));
    std::fs::write(&log, "").unwrap();
    let (mut child, mut ours) = started(at, own, &log);
    let ready = match at {
        "shell" | "stuck" => "READY",
        _ => "\x1b[?1049h",
    };
    let (mut wrote, mut buf) = (Vec::new(), [0u8; 4096]);
    while !String::from_utf8_lossy(&wrote).contains(ready) {
        let n = ours.read(&mut buf).unwrap();
        wrote.extend_from_slice(buf.get(..n).unwrap());
    }
    if at == "flood" {
        ours.write_all(b"L").unwrap();
    }
    // It draws, sleeps or is stuck by now; what it writes meanwhile is read, or not.
    let full = matches!(how, How::ClosedFull | How::ToldFull(_));
    let stop = Instant::now() + Duration::from_millis(300);
    while Instant::now() < stop {
        if full {
            std::thread::sleep(Duration::from_millis(20));
        } else {
            read_some(&ours);
        }
    }
    assert!(
        child.try_wait().unwrap().is_none(),
        "{what}: it ended by itself"
    );
    let pid = rustix::process::Pid::from_child(&child);
    let kept = match how {
        How::Closed | How::ClosedFull => {
            drop(ours);
            None
        }
        How::Told(signal) | How::ToldFull(signal) => {
            kill_process(pid, signal).unwrap();
            Some(ours)
        }
    };
    let status = over(&mut child, kept.as_ref().filter(|_| !full), &what);
    drop(kept);
    let _ = std::fs::remove_file(log);
    status
}

/// A key typed while the program starts is one of the view's: the terminal still holds whole lines back then.
#[test]
fn a_key_typed_before_the_view_is_there_is_obeyed() {
    for wait in [0, 5] {
        let _one = one_at_a_time();
        let log = std::env::temp_dir().join(format!("doze-early-{}", std::process::id()));
        std::fs::write(&log, "").unwrap();
        let (mut child, mut ours) = started("list", true, &log);
        std::thread::sleep(Duration::from_millis(wait));
        ours.write_all(b"q").unwrap();
        let status = over(&mut child, Some(&ours), "a key typed first");
        let _ = std::fs::remove_file(log);
        assert_eq!(status.code(), Some(7), "typed after {wait} ms: {status}");
    }
}

const AT_WHAT: [&str; 4] = ["list", "flood", "shell", "stuck"];

#[test]
fn a_terminal_that_goes_away_ends_the_program() {
    use std::os::unix::process::ExitStatusExt as _;
    for at in AT_WHAT {
        for own in [false, true] {
            for how in [How::Closed, How::ClosedFull] {
                let status = ended(at, own, how);
                // Or the write that found it gone was first, which ends the view as well.
                let over = status.signal() == Some(1) || status.code() == Some(8);
                assert!(over, "{at}, own {own}, {how:?}: {status}");
            }
        }
    }
}

#[test]
fn a_signal_ends_the_program_whatever_it_is_at() {
    use std::os::unix::process::ExitStatusExt as _;
    for at in AT_WHAT {
        for (signal, number) in [(Signal::TERM, 15), (Signal::HUP, 1), (Signal::INT, 2)] {
            let status = ended(at, true, How::Told(signal));
            assert_eq!(status.signal(), Some(number), "{at}: {status}");
        }
        let status = ended(at, true, How::ToldFull(Signal::TERM));
        assert_eq!(status.signal(), Some(15), "{at}, not read: {status}");
    }
}
