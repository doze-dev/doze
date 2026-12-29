//! What a program says, with a limit on how long it is waited for.
#![allow(clippy::unwrap_used)]
/// A program that never ends is ended, and a long answer is had whole.
#[cfg(unix)]
#[test]
fn a_program_is_not_waited_for_without_end() {
    use doze_os::process::output_within;
    use std::time::{Duration, Instant};
    let run =
        |line: &str, most| output_within(std::process::Command::new("sh").args(["-c", line]), most);
    let from = Instant::now();
    let why = run("echo a; exec sleep 60", Duration::from_millis(200)).unwrap_err();
    assert_eq!(why.kind(), std::io::ErrorKind::TimedOut);
    assert!(from.elapsed() < Duration::from_secs(5));
    let long = run("yes | head -n 200000", Duration::from_secs(20)).unwrap();
    assert_eq!(long.len(), 400_000);
}

/// One that has said all, and goes on for a reason of its own, is had with what it said.
#[cfg(unix)]
#[test]
fn one_that_closed_its_output_is_not_waited_for_either() {
    let from = std::time::Instant::now();
    let mut line = std::process::Command::new("sh");
    line.args(["-c", "echo a; exec >&-; exec sleep 60"]);
    let most = std::time::Duration::from_millis(300);
    assert_eq!(
        doze_os::process::output_within(&mut line, most).unwrap(),
        "a\n"
    );
    assert!(from.elapsed() < std::time::Duration::from_secs(5));
}
