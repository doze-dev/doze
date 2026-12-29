#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;

fn sh(script: &str) -> Command {
    let mut c = Command::new("/bin/sh");
    c.args(["-c", script]);
    c
}

/// Ends `script` once `before` it is done; how it ended, and how long that took.
fn halted(before: &str, script: &str) -> (Ended, Duration) {
    let h = Halt::default();
    let (runs, script) = (h.clone(), format!("{before}\necho up >&2; {script}"));
    let t = thread::spawn(move || runs.run(sh(&script)).unwrap());
    until(|| h.says().as_deref() == Some("up"));
    let began = Instant::now();
    h.end();
    h.end();
    (t.join().unwrap(), began.elapsed())
}

fn until(it: impl Fn() -> bool) {
    let began = Instant::now();
    while !it() {
        assert!(began.elapsed() < Duration::from_secs(10), "it never was");
        thread::sleep(LOOK_EVERY);
    }
}

#[test]
fn a_command_that_ends_says_what_it_printed() {
    let h = Halt::default();
    let ran = h.run(sh("echo out; echo err >&2; exit 3")).unwrap();
    let Ended::Itself { status, out, err } = ran else {
        panic!("nobody ended it")
    };
    assert_eq!(status.code(), Some(3));
    assert_eq!((out, err), (b"out\n".to_vec(), b"err\n".to_vec()));
    assert!(!h.is_there());
}

/// What it waits for is known while it does, and not only once it has ended.
#[test]
fn a_command_is_heard_on_its_way() {
    let h = Halt::default();
    let runs = h.clone();
    let t = thread::spawn(move || {
        runs.run(sh("echo '  › fetching kafka' >&2; exec sleep 60"))
            .unwrap()
    });
    until(|| h.says().as_deref() == Some("fetching kafka"));
    h.end();
    assert!(matches!(t.join().unwrap(), Ended::Halted));
    assert_eq!(h.says(), None, "it is ending");
}

#[test]
fn a_command_is_asked_to_end_and_killed_when_it_does_not() {
    let (ended, took) = halted("", "exec sleep 60");
    assert!(matches!(ended, Ended::Halted) && took < GRACE);
    let (ended, took) = halted("trap '' TERM", "while :; do sleep 0.1; done");
    assert!(matches!(ended, Ended::Halted));
    assert!(took >= GRACE && took < GRACE * 3, "{took:?}");
}

/// What it started keeps its output open: it is not waited for.
#[test]
fn what_a_command_left_behind_is_not_waited_for() {
    let (ended, took) = halted("sleep 8 &", "exec sleep 60");
    assert!(matches!(ended, Ended::Halted) && took < GRACE);
}

#[test]
fn none_begins_after_the_end() {
    let h = Halt::default();
    h.end();
    assert!(matches!(h.run(sh("exit 0")).unwrap(), Ended::Halted));
    assert!(h.asked() && !h.is_there());
}

/// The start of a command does not come back while the folder it is to begin in is on a disk that hangs. Ending it takes no
/// time all the same, for the thread that draws is the one that does; the action is over, and what starts late is ended.
#[test]
fn a_start_that_hangs_holds_up_nobody() {
    let mark = tempfile::tempdir().unwrap();
    let file = mark.path().join("ran");
    let mut cmd = sh(&format!("sleep 1; touch '{}'", file.display()));
    let begin = move || {
        thread::sleep(Duration::from_secs(3));
        cmd.spawn()
    };
    let h = Halt::default();
    let runs = h.clone();
    let t = thread::spawn(move || runs.run_begun(begin).unwrap());
    until(|| h.is_there());
    thread::sleep(Duration::from_millis(300));

    let began = Instant::now();
    crate::drawing::mark();
    assert!(!h.asked() && h.says().is_none());
    h.end();
    crate::drawing::unmark();
    assert!(
        began.elapsed() < Duration::from_millis(500),
        "the window waited"
    );
    assert!(matches!(t.join().unwrap(), Ended::Halted));
    assert!(
        began.elapsed() < Duration::from_millis(1500),
        "the action waited"
    );
    assert!(h.is_there(), "its start still hangs");
    until(|| !h.is_there());
    thread::sleep(Duration::from_millis(1500));
    assert!(!file.exists(), "it ran after it was ended");
}

#[test]
fn with_no_thread_to_be_had_it_says_so() {
    crate::apart::tests::NONE.set(true);
    let h = Halt::default();
    let ran = h.run(sh("exit 0"));
    crate::apart::tests::NONE.set(false);
    assert!(ran.is_err() && !h.is_there());
}
