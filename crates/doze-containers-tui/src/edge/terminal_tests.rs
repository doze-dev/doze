#![allow(clippy::unwrap_used, clippy::panic)]

use super::*;
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{LocalModes, tcgetattr};
use std::fs::File;
use std::io::Read as _;
use std::os::unix::process::ExitStatusExt as _;
use std::process::{Command, ExitStatus, Stdio};

/// What tells the child below what to do; without it, it does nothing.
const ENDS: &str = "DOZE_TUI_TEST_ENDS";

/// Not a test of its own: the program the tests below start on a terminal of its own and end.
#[test]
fn child_that_takes_its_terminal() {
    let Ok(how) = std::env::var(ENDS) else { return };
    // As the command that opens the view does, for as long as it runs: no other thread can print meanwhile.
    let _held = io::stdout().lock();
    let screen = Screen::enter().unwrap();
    let ready = || {
        io::stdout().write_all(b"READY").unwrap();
        io::stdout().flush().unwrap();
    };
    match how.as_str() {
        "panic" => {
            ready();
            let _ = std::thread::spawn(|| panic!("a thread of the view")).join();
        }
        // The signal comes while a write is stuck, which it does not wait out.
        "stuck" => {
            let _stuck = writing();
            ready();
            std::thread::sleep(Duration::from_secs(20));
        }
        "shell" => screen.lend(|| {
            ready();
            std::thread::sleep(Duration::from_secs(20));
        }),
        _ => {
            ready();
            std::thread::sleep(Duration::from_secs(20));
        }
    }
    std::process::exit(7);
}

/// Runs the child on a terminal of its own, ends it with `signal` once it draws, and gives back how it ended, what
/// it wrote and whether the terminal reads whole lines and echoes again.
fn ended(how: &str, signal: Option<rustix::process::Signal>) -> (ExitStatus, String, bool) {
    let ours = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    grantpt(&ours).unwrap();
    unlockpt(&ours).unwrap();
    let name = ptsname(&ours, Vec::new()).unwrap();
    let tty = File::options()
        .read(true)
        .write(true)
        .open(name.to_str().unwrap())
        .unwrap();
    let cooked = LocalModes::ICANON | LocalModes::ECHO;
    assert!(tcgetattr(&tty).unwrap().local_modes.contains(cooked));
    let side = || Stdio::from(tty.try_clone().unwrap());
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "edge::terminal::tests::child_that_takes_its_terminal",
        ])
        .arg("--nocapture")
        .env(ENDS, how)
        .stdin(side())
        .stdout(side())
        .stderr(side())
        .spawn()
        .unwrap();
    let (mut from, mut wrote) = (File::from(ours), Vec::new());
    read_until(&mut from, &mut wrote, "READY");
    if let Some(signal) = signal {
        let pid = rustix::process::Pid::from_child(&child);
        rustix::process::kill_process(pid, signal).unwrap();
    }
    // Read while it ends, as a terminal does.
    let reader = std::thread::spawn(move || {
        read_until(&mut from, &mut wrote, "DONE");
        (from, wrote)
    });
    let until = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > until {
            child.kill().unwrap();
            panic!("{how}: the program did not end");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    (&tty).write_all(b"DONE").unwrap();
    let (open, wrote) = reader.join().unwrap();
    // While our end is open: Linux hangs a terminal up when that closes, and tells nothing of it any more.
    let again = tcgetattr(&tty).unwrap().local_modes.contains(cooked);
    drop(open);
    let all = String::from_utf8_lossy(&wrote).into_owned();
    (status, all, again)
}

/// Reads what is written to a terminal, from its other end, until `mark` is in it.
fn read_until(from: &mut File, wrote: &mut Vec<u8>, mark: &str) {
    let mut buf = [0u8; 4096];
    while !String::from_utf8_lossy(wrote).contains(mark) {
        let n = from.read(&mut buf).unwrap();
        assert!(n > 0, "no {mark}: {:?}", String::from_utf8_lossy(wrote));
        wrote.extend_from_slice(&buf[..n]);
    }
}

/// Off the alternate screen, the cursor shown, pastes unmarked: as `q` leaves it.
fn after_ready(all: &str) -> &str {
    all.split_once("READY").unwrap().1
}

#[test]
fn a_signal_gives_the_terminal_back_and_still_ends_the_program_as_itself() {
    use rustix::process::Signal;
    for (signal, number) in [(Signal::TERM, SIGTERM), (Signal::HUP, SIGHUP)] {
        for how in ["draws", "stuck"] {
            let (status, all, cooked) = ended(how, Some(signal));
            assert_eq!(status.signal(), Some(number), "{how}: {all:?}");
            let after = after_ready(&all);
            for part in ["\x1b[?1049l", "\x1b[?25h", "\x1b[?2004l"] {
                assert!(after.contains(part), "{how}: {after:?}");
            }
            assert!(cooked, "{how}: the terminal is still raw");
        }
    }
}

/// While a shell has it the terminal is on the person's own screen: that is not left a second time.
#[test]
fn a_signal_while_a_shell_has_the_terminal_gives_it_back() {
    let (status, all, cooked) = ended("shell", Some(rustix::process::Signal::TERM));
    assert_eq!((status.signal(), cooked), (Some(SIGTERM), true), "{all:?}");
    let after = after_ready(&all);
    assert!(after.contains("\x1b[?25h") && !after.contains("\x1b[?1049l"));
}

#[test]
fn a_panic_is_read_on_the_persons_own_screen() {
    let (status, all, cooked) = ended("panic", None);
    assert_eq!((status.code(), cooked), (Some(7), true), "{all:?}");
    let after = after_ready(&all);
    let left = after.find("\x1b[?1049l").unwrap();
    assert!(
        left < after.find("a thread of the view").unwrap(),
        "{after:?}"
    );
}
