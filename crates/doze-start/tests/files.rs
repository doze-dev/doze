//! What a started program has of this process's open files.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::io::{Read as _, Write as _};
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A pipe of which every program would have both ends: nothing says that it is not to.
fn unmarked_pipe() -> (std::io::PipeReader, std::io::PipeWriter) {
    let (from, to) = std::io::pipe().unwrap();
    for fd in [from.as_raw_fd(), to.as_raw_fd()] {
        #[allow(unsafe_code)]
        // SAFETY: fcntl on a descriptor of ours, with integers alone.
        let set = unsafe { libc::fcntl(fd, libc::F_SETFD, 0) };
        assert_eq!(set, 0);
    }
    (from, to)
}

/// Whether the other end of `from` is still open somewhere once ours is not.
fn held_open(mut from: std::io::PipeReader) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(from.read(&mut [0]));
    });
    rx.recv_timeout(Duration::from_millis(500)).is_err()
}

fn sleeps(cmd: &mut Command) -> Child {
    cmd.arg("30").stdin(Stdio::null()).spawn().unwrap()
}

/// One test, so that no other starts a program while a pipe is unmarked.
#[test]
fn a_program_has_its_standard_files_alone() {
    let (from, to) = unmarked_pipe();
    // Far above the others: the highest is looked at too.
    let mut many: Vec<OwnedFd> = Vec::new();
    for _ in 0..100 {
        many.push(to.try_clone().unwrap().into());
    }
    let high = many.pop().unwrap();
    drop(many);
    #[allow(unsafe_code)]
    // SAFETY: as above.
    unsafe {
        libc::fcntl(high.as_raw_fd(), libc::F_SETFD, 0)
    };
    let mut child = sleeps(&mut doze_start::program("/bin/sleep"));
    drop((to, high));
    let held = held_open(from);
    let _ = child.kill();
    let _ = child.wait();
    assert!(!held, "the program has a pipe of this process");

    // The same way of asking sees one that was handed on.
    let (from, to) = unmarked_pipe();
    let mut child = sleeps(&mut Command::new("/bin/sleep"));
    drop(to);
    let held = held_open(from);
    let _ = child.kill();
    let _ = child.wait();
    assert!(held);

    // Its input, its output and its errors are what they were set to.
    let mut child = doze_start::program("/bin/sh")
        .args(["-c", "cat; echo err >&2; exit 7"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"in").unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        (out.status.code(), &out.stdout[..], &out.stderr[..]),
        (Some(7), &b"in"[..], &b"err\n"[..])
    );
    // One that cannot be started is still told.
    let none = doze_start::program("/none/such").spawn();
    assert_eq!(none.unwrap_err().kind(), std::io::ErrorKind::NotFound);
}

/// `cargo test -p doze-start --release -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn how_long_a_start_takes() {
    let middle = |make: fn() -> Command| {
        let mut took: Vec<Duration> = (0..200)
            .map(|_| {
                let at = Instant::now();
                make().status().unwrap();
                at.elapsed()
            })
            .collect();
        took.sort_unstable();
        took[100]
    };
    let plain = middle(|| Command::new("/usr/bin/true"));
    let ours = middle(|| doze_start::program("/usr/bin/true"));
    println!("start to end: {plain:?} plain, {ours:?} with no file of ours");
}
