//! Reads of a local socket that no end can pass by, and ends that arrive.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // WHY: tests

use doze_local::LocalStream;
use std::io::{ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn pair() -> (LocalStream, LocalStream) {
    let (a, b) = UnixStream::pair().unwrap();
    (a.into(), b.into())
}

/// macOS loses an end only to a thread that goes to sleep in a read. A socket set not to block fails a plain read that
/// finds nothing, so these slept somewhere else.
#[test]
fn a_read_waits_but_never_in_the_read() {
    let (ours, theirs) = UnixStream::pair().unwrap();
    ours.set_nonblocking(true).unwrap();
    let mut ours = LocalStream::from(ours);
    let writer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        (&theirs).write_all(b"x").unwrap();
        std::thread::sleep(Duration::from_millis(50));
        theirs.shutdown(Shutdown::Write).unwrap();
        theirs
    });
    let mut got = [0u8; 4];
    assert_eq!(ours.read(&mut got).unwrap(), 1);
    assert_eq!(ours.read_within(&mut got, None).unwrap(), 0);
    drop(writer.join().unwrap());
}

#[test]
fn a_read_keeps_to_its_limit() {
    let (ours, mut theirs) = pair();
    let limit = Duration::from_millis(30);
    let from = Instant::now();
    let e = ours.read_within(&mut [0u8; 1], Some(limit)).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::WouldBlock);
    assert!(from.elapsed() >= limit);
    ours.set_read_timeout(Some(limit)).unwrap();
    let from = Instant::now();
    let e = (&ours).read(&mut [0u8; 1]).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::WouldBlock);
    assert!(from.elapsed() >= limit);
    // What is there is read with no time left, bytes and an end.
    let none = Some(Duration::ZERO);
    theirs.write_all(b"x").unwrap();
    theirs.shutdown(Shutdown::Write).unwrap();
    assert_eq!(ours.read_within(&mut [0u8; 4], none).unwrap(), 1);
    assert_eq!(ours.read_within(&mut [0u8; 4], none).unwrap(), 0);
}

#[test]
fn a_reader_that_waits_is_woken_by_an_end_from_either_side() {
    for by_peer in [true, false] {
        let (mut ours, theirs) = pair();
        let ending = if by_peer { &theirs } else { &ours }.try_clone().unwrap();
        let ender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            ending.shutdown(Shutdown::Both).unwrap();
        });
        ours.set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        assert_eq!(ours.read(&mut [0u8; 1]).unwrap(), 0);
        ender.join().unwrap();
    }
}

/// macOS refuses to end both ways at once when the peer has half-closed, and tells the peer nothing.
#[test]
fn a_peer_that_half_closed_first_sees_the_end_beside_an_open_second_handle() {
    let (ours, theirs) = pair();
    let kept = ours.try_clone().unwrap();
    theirs.shutdown(Shutdown::Write).unwrap();
    ours.shutdown(Shutdown::Both).unwrap();
    let limit = Some(Duration::from_secs(5));
    assert_eq!(theirs.read_within(&mut [0u8; 1], limit).unwrap(), 0);
    // Ended already: nothing is left to end, and that is no error.
    ours.shutdown(Shutdown::Both).unwrap();
    drop(kept);
}

/// Lets an end come as a reader goes to sleep, again and again: how often, or at which time the reader slept through it.
fn ends_at_the_entry(by_peer: bool, within: Duration) -> Result<usize, usize> {
    let slot = Arc::new(Mutex::new(None::<LocalStream>));
    let [go, entering, done] = [(); 3].map(|()| Arc::new(AtomicUsize::new(0)));
    let over = Arc::new(AtomicBool::new(false));
    let reader = {
        let (slot, over) = (slot.clone(), over.clone());
        let (go, entering, done) = (go.clone(), entering.clone(), done.clone());
        std::thread::spawn(move || {
            for round in 1.. {
                while go.load(Ordering::Acquire) < round {
                    if over.load(Ordering::Relaxed) {
                        return;
                    }
                    std::hint::spin_loop();
                }
                let mut socket = slot.lock().unwrap().take().unwrap();
                entering.store(round, Ordering::Release);
                assert_eq!(socket.read(&mut [0u8; 8]).unwrap(), 0);
                done.store(round, Ordering::Release);
            }
        })
    };
    let (began, mut rounds) = (Instant::now(), 0);
    while began.elapsed() < within {
        rounds += 1;
        let (ours, theirs) = pair();
        let ending = if by_peer { &theirs } else { &ours }.try_clone().unwrap();
        *slot.lock().unwrap() = Some(ours);
        go.store(rounds, Ordering::Release);
        while entering.load(Ordering::Acquire) < rounds {
            std::hint::spin_loop();
        }
        // The first 2 us of the read, where the end is lost.
        let delay = Duration::from_nanos(rounds as u64 * 37 % 2000);
        let entered = Instant::now();
        while entered.elapsed() < delay {
            std::hint::spin_loop();
        }
        ending.shutdown(Shutdown::Both).unwrap();
        let ended = Instant::now();
        while done.load(Ordering::Acquire) < rounds {
            if ended.elapsed() > Duration::from_millis(500) {
                return Err(rounds);
            }
            std::hint::spin_loop();
        }
        drop(theirs);
    }
    over.store(true, Ordering::Relaxed);
    reader.join().unwrap();
    Ok(rounds)
}

/// The race itself, for a macOS or a `local.rs` that is new.
#[test]
#[ignore = "stress: some million ends in 20 s, on two processors"]
fn no_end_is_slept_through_at_the_entry() {
    for by_peer in [true, false] {
        let ends = ends_at_the_entry(by_peer, Duration::from_secs(10));
        eprintln!("ends by the peer {by_peer}: {ends:?}");
        assert!(ends.is_ok(), "slept through: {ends:?}");
    }
}

/// What the peer said before it closed is read by who sets a limit first (macOS has an error for that).
#[test]
fn the_last_words_of_a_peer_that_has_closed_are_read_with_a_limit() {
    let (mut ours, mut theirs) = pair();
    theirs.write_all(b"bye").unwrap();
    drop(theirs);
    for limit in [Some(Duration::from_secs(1)), None] {
        ours.set_read_timeout(limit).unwrap();
        ours.set_write_timeout(limit).unwrap();
    }
    let mut said = String::new();
    ours.read_to_string(&mut said).unwrap();
    assert_eq!(said, "bye");
    let none = ours.set_read_timeout(Some(Duration::ZERO));
    assert!(none.is_err(), "no time at all is no limit");
}
