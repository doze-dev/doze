//! The ports the engine looks for are nobody's when it hands them out: a program that is being started at the same moment
//! must not go away with the socket of the look, which would listen for as long as that program runs.
#![allow(clippy::unwrap_used, clippy::panic)]
#![cfg(unix)]

use std::sync::atomic::{AtomicBool, Ordering};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_program_is_started_with_a_port_that_is_only_looked_at() {
    let over = std::sync::Arc::new(AtomicBool::new(false));
    let looks: Vec<_> = (0..2)
        .map(|_| {
            let over = over.clone();
            std::thread::spawn(move || {
                let mut ports = Vec::new();
                while !over.load(Ordering::Relaxed) && ports.len() < 5000 {
                    ports.push(doze_engine::ports::free_port().unwrap());
                }
                ports
            })
        })
        .collect();
    let mut started = Vec::new();
    for _ in 0..200 {
        let mut c = tokio::process::Command::new("/bin/sleep");
        c.arg("30");
        started.push(doze_os::tree::Tree::spawn(c).unwrap());
    }
    over.store(true, Ordering::Relaxed);
    let ports: Vec<u16> = looks.into_iter().flat_map(|l| l.join().unwrap()).collect();
    let taken = |p: &&u16| std::net::TcpListener::bind(("127.0.0.1", **p)).is_err();
    let taken: Vec<&u16> = ports.iter().filter(taken).collect();
    assert!(!ports.is_empty());
    assert!(
        taken.is_empty(),
        "{} of {}: {taken:?}",
        taken.len(),
        ports.len()
    );
}
