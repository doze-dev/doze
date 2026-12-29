use super::*;
use std::io::Write as _;
use std::os::unix::net::UnixStream;

/// A container that writes `piece` for as long as anybody reads.
fn floods(piece: Vec<u8>) -> LocalStream {
    let (ours, mut engine) = UnixStream::pair().unwrap();
    std::thread::spawn(move || while engine.write_all(&piece).is_ok() {});
    ours.into()
}

/// The engine sends a kept log and closes at once, so its end has often gone before the first read. What it sent is
/// read to the end, a last line without a line feed too: macOS refuses a timeout on such a socket, and that refusal
/// once passed for a container that wrote nothing.
#[test]
fn a_log_the_engine_has_already_closed_is_read_to_its_end() {
    let (ours, mut engine) = UnixStream::pair().unwrap();
    engine
        .write_all(b"starting\nFATAL: missing DATABASE_URL")
        .unwrap();
    drop(engine);
    let read = read(&ours.into(), false, 60);
    assert_eq!(read.unwrap(), ["starting", "FATAL: missing DATABASE_URL"]);
}

/// A log that never ends has its last lines and no more, and the reading is over.
#[test]
fn a_log_without_an_end_is_read_no_further_than_its_last_lines() {
    let short = floods(b"0123456789\n".repeat(1000));
    let from = Instant::now();
    let lines = read(&short, false, 60).unwrap();
    assert!((60..=61).contains(&lines.len()), "{}", lines.len());
    assert!(from.elapsed() < TAKES * 3, "{:?}", from.elapsed());
}

#[test]
fn neither_long_lines_nor_one_endless_line_are_held_whole() {
    let mut long = vec![b'x'; 30 << 10];
    long.push(b'\n');
    let lines = read(&floods(long), false, 2000).unwrap();
    let weight = lines.iter().map(String::len).sum::<usize>();
    assert!(weight <= WEIGHT, "{weight}");
    for framed in [false, true] {
        // One frame that says it is as long as a frame can be, and never ends.
        let mut head = vec![1, 0, 0, 0, 255, 255, 255, 255];
        head.truncate(if framed { 8 } else { 0 });
        let (ours, mut engine) = UnixStream::pair().unwrap();
        std::thread::spawn(move || {
            let _ = engine.write_all(&head);
            while engine.write_all(&[b'y'; 4096]).is_ok() {}
        });
        let lines = read(&ours.into(), framed, 60).unwrap();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].len() <= 32 << 10, "{}", lines[0].len());
    }
}

/// One that says a word now and then does not hold the reading longer than its time.
#[test]
fn a_log_that_trickles_ends_with_the_time() {
    let (ours, mut engine) = UnixStream::pair().unwrap();
    std::thread::spawn(move || {
        while engine.write_all(b"tick\n").is_ok() {
            std::thread::sleep(Duration::from_millis(300));
        }
    });
    let from = Instant::now();
    assert!(!read(&ours.into(), false, 60).unwrap().is_empty());
    assert!(from.elapsed() < TAKES * 3, "{:?}", from.elapsed());
}
