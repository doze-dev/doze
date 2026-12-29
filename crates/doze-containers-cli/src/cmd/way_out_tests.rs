//! Sessions with a terminal against an engine that stops answering, and against one that is only quiet.
#![allow(clippy::unwrap_used)]

use super::*;
use crate::cmd::scripted::{Scripted, always, container, known};
use serde_json::json;

/// `exec -it web sh` with these keys, typed at these times, and an engine that says `resize` to a new size.
fn session(tag: &str, resize: String, typed: &[(u64, u8)]) -> (u8, String) {
    let web = container("web", "running", json!({"request": {"tty": true}}));
    let mut script = known(&web).to_vec();
    // The session's stream has no line in the script: it stays open and says nothing.
    script.push(always("container.exec", json!({"stream": "T9"})));
    script.push(resize);
    let mut s = Scripted::new(tag, &script);
    s.term.stdin = true;
    s.size = Some((80, 24));
    s.typed = typed
        .iter()
        .map(|(at, key)| (Duration::from_millis(*at), *key))
        .collect();
    let (code, _, err) = s.dzc(&["exec", "-it", "web", "sh"]);
    (code, err)
}

#[test]
fn ctrl_c_leaves_a_session_whose_engine_does_not_answer() {
    let silent = json!({"on": "stream.resize", "repeat": true, "frames": []}).to_string();
    let (code, err) = session("frozen", silent, &[(100, 3), (8000, 3)]);
    assert_eq!(code, 10, "{err}");
    let told =
        "\r\n  the containers engine does not answer. Press Ctrl-C again to leave this session\r\n";
    assert!(err.starts_with(told), "{err:?}");
    assert!(
        err.contains("the containers engine does not answer, so its session was left")
            && err.contains("what ran in web may still run")
            && err.contains("fix: dzc doctor"),
        "{err}"
    );
}

/// A program that takes Ctrl-C and writes nothing, on an engine that answers: the session is its own.
#[test]
fn ctrl_c_in_a_quiet_session_is_the_programs() {
    let done = always("stream.resize", json!({"done": {}}));
    let (code, err) = session(
        "quiet",
        done,
        &[
            (100, 3),
            (300, 3),
            (500, 3),
            (2000, 3),
            (4000, 3),
            (6000, 4),
        ],
    );
    // The keys end after 7 s, and with them the scripted session.
    assert!(!err.contains("does not answer"), "{err}");
    assert_ne!(code, 10);
}

/// Slow for a while, then well again: the session is the program's as before.
#[test]
fn an_engine_that_answers_again_has_its_session_back() {
    let well = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (tx, presses) = mpsc::channel();
    let answers = Arc::clone(&well);
    let answers: Answers = Arc::new(move |_| answers.load(std::sync::atomic::Ordering::SeqCst));
    let mut w = WayOut::new(presses, answers);
    let mut until = |want: Way, most: u64| {
        let from = Instant::now();
        while from.elapsed() < Duration::from_secs(most) {
            let way = w.look(false, &|| None);
            if way == want {
                return true;
            }
            assert_eq!(way, Way::Go);
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    tx.send(()).unwrap();
    assert!(until(Way::Tell, 5));
    // Still silent: it is asked again, and nothing more is said.
    assert!(!until(Way::Leave, 2));
    well.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(until(Way::Back, 5));
    tx.send(()).unwrap();
    assert!(!until(Way::Leave, 2), "Ctrl-C is the program's again");
}

#[test]
fn ctrl_c_is_known_in_both_the_ways_terminals_send_it() {
    assert!(ctrl_c(b"\x03") && ctrl_c(b"ab\x03") && ctrl_c(b"\x1b[99;5u"));
    assert!(!ctrl_c(b"c") && !ctrl_c(b"\x1b[99;1u") && !ctrl_c(b"\x04"));
}
