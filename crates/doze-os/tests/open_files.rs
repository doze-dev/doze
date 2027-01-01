//! Programs started while other threads open ports, connections, pipes and files: none has one of them.
#![cfg(any(target_os = "macos", target_os = "linux"))]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::io::Read as _;
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a daemon opens at work: a port to listen at, a pipe, a pair of sockets, a file, and with `connect` a connection to
/// the port from both sides. The system keeps a connection's port for a while after its end, and has some 16,000.
fn opened(connect: bool) -> std::io::Result<()> {
    let at = TcpListener::bind(("127.0.0.1", 0))?;
    let ends = if connect {
        let there = TcpStream::connect(at.local_addr()?)?;
        Some((there, at.accept()?))
    } else {
        None
    };
    let pipe = std::io::pipe()?;
    let pair = UnixStream::pair()?;
    let file = std::fs::File::open("/dev/null")?;
    drop((at, ends, pipe, pair, file));
    Ok(())
}

/// The open files of `pids` besides the standard ones, as the system tells them.
#[cfg(target_os = "macos")]
fn files_of(pids: &[u32]) -> Vec<String> {
    let pids: Vec<String> = pids.iter().map(ToString::to_string).collect();
    let out = doze_os::start::program("lsof")
        .args(["-nP", "-a", "-d", "3-99999", "-p", &pids.join(",")])
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&out.stdout);
    told.lines().skip(1).map(str::to_owned).collect()
}

#[cfg(target_os = "linux")]
fn files_of(pids: &[u32]) -> Vec<String> {
    let of = |pid: &u32| {
        let files = std::fs::read_dir(format!("/proc/{pid}/fd")).unwrap();
        files.filter_map(|f| {
            let path = f.ok()?.path();
            let n: u32 = path.file_name()?.to_str()?.parse().ok()?;
            let what = std::fs::read_link(&path).unwrap_or_default();
            (n > 2).then(|| format!("{} {}", path.display(), what.display()))
        })
    };
    pids.iter().flat_map(of).collect()
}

/// By a pipe of the standard library as `Command::output` makes it, and by trees: both ways a program is started.
#[tokio::test]
async fn a_program_has_no_file_that_is_being_opened_beside_its_start() {
    let over = Arc::new(AtomicBool::new(false));
    let opening = |_| {
        let over = over.clone();
        std::thread::spawn(move || {
            let mut times = 0u32;
            while !over.load(Ordering::Relaxed) {
                opened(times.is_multiple_of(50)).unwrap();
                times += 1;
            }
            times
        })
    };
    let threads: Vec<_> = (0..3).map(opening).collect();
    let mut trees = Vec::new();
    let mut kids = Vec::new();
    for _ in 0..100 {
        let mut c = doze_os::start::async_program("/bin/sleep");
        c.arg("60");
        trees.push(doze_os::tree::Tree::spawn(c).unwrap());
        let mut c = doze_os::start::program("/bin/sleep");
        c.arg("60").stdout(std::process::Stdio::piped());
        kids.push(c.spawn().unwrap());
    }
    over.store(true, Ordering::Relaxed);
    let times: u32 = threads.into_iter().map(|t| t.join().unwrap()).sum();
    let pids = trees.iter().filter_map(doze_os::tree::Tree::pid);
    let pids: Vec<u32> = pids
        .chain(kids.iter().map(std::process::Child::id))
        .collect();
    let held = files_of(&pids);
    for k in &mut kids {
        let _ = k.kill();
        let _ = k.wait();
        // Its output has an end, though the programs of the others may still run.
        let mut all = Vec::new();
        k.stdout.take().unwrap().read_to_end(&mut all).unwrap();
    }
    assert_eq!(pids.len(), 200);
    assert!(
        times >= 200,
        "too few files opened to say anything: {times}"
    );
    assert!(
        held.is_empty(),
        "{} of {times} times:\n{}",
        held.len(),
        held.join("\n")
    );
}
