//! Keystroke-to-echo latency of a container's shell through the hub, against a real engine:
//! `shell_echo SOCKET CONTAINER [N]`. Types `x` N times (then as many backspaces), each timed from the send to the
//! echo's arrival, then `exit`, and prints the program, the latencies and the exit code.
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::indexing_slicing,
    clippy::panic
)]
// WHY: a measurement run by hand: it stops at the first thing that goes wrong, and prints what it measured.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use doze_desk::containers::Reach;
use doze_desk::containers::shell::{ShellIn, ShellOut};
use doze_desk::{EngineSource, Hub, Options};

fn wait(from: &Receiver<ShellOut>, until: Instant) -> Option<ShellOut> {
    while Instant::now() < until {
        if let Ok(o) = from.try_recv() {
            return Some(o);
        }
        std::thread::sleep(Duration::from_micros(50));
    }
    None
}

/// Every thread's voluntary and involuntary context switches so far (0 where /proc is not).
fn switches() -> u64 {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return 0;
    };
    tasks
        .flatten()
        .filter_map(|t| std::fs::read_to_string(t.path().join("status")).ok())
        .flat_map(|s| {
            s.lines()
                .filter(|l| l.contains("ctxt_switches"))
                .filter_map(|l| l.split_whitespace().last()?.parse::<u64>().ok())
                .collect::<Vec<_>>()
        })
        .sum()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (socket, name) = (PathBuf::from(&args[1]), args[2].clone());
    let n: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(200);
    let home = std::env::temp_dir().join(format!("shell-echo-{}", std::process::id()));
    let mut o = Options::new(home);
    o.engine = EngineSource::Socket(socket);
    let hub = Hub::start(o);
    let start = Instant::now();
    while hub.engine().reach != Reach::Connected && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(10));
    }
    if let Some(secs) = std::env::var("IDLE").ok().and_then(|v| v.parse().ok()) {
        let before = switches();
        std::thread::sleep(Duration::from_secs(secs));
        println!(
            "idle {secs} s, no shell: {} context switches",
            switches() - before
        );
    }
    let t = Instant::now();
    let link = hub.container_shell(&name, (100, 30));
    let mut program = String::new();
    let mut first = None;
    // The prompt: everything said in the first second.
    while let Some(o) = wait(&link.from, Instant::now() + Duration::from_millis(600)) {
        match o {
            ShellOut::Began(p) => program = p,
            ShellOut::Bytes(_) if first.is_none() => first = Some(t.elapsed()),
            ShellOut::Failed(why) => panic!("{why}"),
            _ => {}
        }
    }
    // Idle with the shell open: every thread's context switches (Linux) over IDLE seconds.
    if let Some(secs) = std::env::var("IDLE").ok().and_then(|v| v.parse().ok()) {
        let before = switches();
        std::thread::sleep(Duration::from_secs(secs));
        println!(
            "idle {secs} s: {} context switches in the whole process (hub threads included)",
            switches() - before
        );
    }
    let mut took = Vec::new();
    for key in std::iter::repeat_n(b'x', n).chain(std::iter::repeat_n(0x7f, n)) {
        let sent = Instant::now();
        link.to.send_blocking(ShellIn::Keys(vec![key])).unwrap();
        match wait(&link.from, sent + Duration::from_secs(2)) {
            Some(ShellOut::Bytes(_)) => took.push(sent.elapsed()),
            other => panic!("no echo: {other:?}"),
        }
    }
    link.to
        .send_blocking(ShellIn::Keys(b"exit 3\r".to_vec()))
        .unwrap();
    let mut code = None;
    while let Some(o) = wait(&link.from, Instant::now() + Duration::from_secs(5)) {
        if let ShellOut::Ended(c) = o {
            code = Some(c);
            break;
        }
    }
    took.sort();
    let at = |q: f64| took[((took.len() as f64 - 1.) * q) as usize];
    println!("program {program}");
    println!("open_to_first_output {:?}", first.unwrap_or_default());
    println!(
        "echo n={} p50 {:?} p95 {:?} max {:?}",
        took.len(),
        at(0.5),
        at(0.95),
        at(1.)
    );
    println!("ended {code:?}");
}
