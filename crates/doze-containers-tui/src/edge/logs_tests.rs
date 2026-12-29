use super::*;
use std::os::unix::net::UnixStream;

/// A quiet log is waited for with no look now and then, and leaving its screen ends that wait at once. macOS sleeps through
/// an end only in a read, and a socket set not to block fails a plain read that finds nothing: the wait is elsewhere.
#[test]
fn a_quiet_log_is_waited_for_until_its_screen_is_left() {
    let (ours, mut engine) = UnixStream::pair().unwrap();
    ours.set_nonblocking(true).unwrap();
    let (reading, (tx, rx)) = (Reading::default(), std::sync::mpsc::channel());
    let me = reading.clone();
    let reader = std::thread::spawn(move || {
        me.pass_on(ours.into(), false, 0, |lines| tx.send(lines).is_ok())
    });
    std::thread::sleep(Duration::from_millis(50));
    engine.write_all(b"one\n").unwrap();
    assert_eq!(rx.recv().unwrap(), ["one"]);
    std::thread::sleep(Duration::from_millis(50));
    assert!(!reader.is_finished());
    // The engine's side stays open and says nothing: only the reader's own end can wake it.
    let left = std::time::Instant::now();
    reading.stop();
    reader.join().unwrap().unwrap();
    assert!(left.elapsed() < Duration::from_secs(1));
}

#[test]
fn saving_a_log_again_leaves_the_first_one_alone() {
    let dir = std::env::temp_dir().join(format!("dzc-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("web.log").display().to_string();
    save(&file, &["first".to_owned()]);
    save(&file, &["second".to_owned()]);
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    assert_eq!(
        (read("web.log"), read("web-2.log")),
        ("first\n".into(), "second\n".into())
    );
    std::fs::remove_dir_all(&dir).unwrap();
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
    let read = read_out(ours.into(), false);
    assert_eq!(read.unwrap(), ["starting", "FATAL: missing DATABASE_URL"]);
}

/// Once a log is read again, nothing of the reading before reaches the screen: it would stand there twice.
#[test]
fn a_reading_that_was_stopped_says_nothing_more() {
    let reading = Reading::default();
    assert!(reading.give(0, || true));
    reading.stop();
    assert!(!reading.give(0, || panic!("it spoke")));
    assert!(reading.give(1, || true));
}
