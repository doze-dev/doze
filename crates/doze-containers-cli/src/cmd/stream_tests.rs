//! `exec` and `logs` against the scripted engine.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::Signal;
use crate::cmd::scripted::{Full, Head, Scripted, always, container, id, known, refuses};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn stopped(tag: &str, phase: &str) -> Scripted {
    let web = container("web", phase, json!({"exit_code": 137}));
    let mut script = known(&web).to_vec();
    let said = format!("Container {} is not running", id("web"));
    script.push(refuses("container.exec", "conflict", &said));
    let rm = "cannot remove container \"web\": container is running: stop the container before removing or force remove";
    script.push(refuses("container.remove", "conflict", rm));
    Scripted::new(tag, &script)
}

#[test]
fn a_command_in_a_stopped_container_says_so_and_offers_its_start() {
    let (code, out, err) = stopped("exec-stopped", "exited").dzc(&["exec", "web", "ls"]);
    assert_eq!((code, out.as_str()), (1, ""));
    let said = "error[DZ0712]: web is stopped, so nothing runs in it\n  fix: dzc start web\n";
    assert_eq!(err, said);
    let (_, _, err) = stopped("exec-made", "created").dzc(&["exec", "web", "ls"]);
    assert!(
        err.contains("web was made and has not been started"),
        "{err}"
    );
}

#[test]
fn removal_by_force_is_advised_only_of_a_container_that_runs() {
    let (code, _, err) = stopped("rm-running", "running").dzc(&["rm", "web"]);
    assert_eq!(code, 1);
    assert!(err.ends_with("  fix: dzc rm -f web\n"), "{err}");
    // One that is not running was refused for something else, which force is no answer to.
    let (_, _, err) = stopped("rm-other", "exited").dzc(&["rm", "web"]);
    assert!(!err.contains("rm -f"), "{err}");
    let paused = [
        known(&container("web", "running", json!({}))).to_vec(),
        vec![refuses(
            "container.exec",
            "conflict",
            "Container 0123 is paused, unpause the container before exec",
        )],
    ]
    .concat();
    let (_, _, err) = Scripted::new("exec-paused", &paused).dzc(&["exec", "web", "ls"]);
    assert!(
        err.contains("web is paused, so no command runs in it\n"),
        "{err}"
    );
    assert!(err.contains("docker unpause web"), "{err}");
}

/// The container `web`, awake, whose output (`logs`), command (`exec`) and own process (`run`) write two lines.
fn writes(tag: &str) -> Scripted {
    let web = container("web", "running", json!({}));
    let mut script = known(&web).to_vec();
    for op in ["container.logs", "container.exec", "container.attach"] {
        script.push(always(op, json!({"stream": "T1"})));
    }
    script.push(always("container.create", json!({"container": web})));
    script.push(always("container.start", json!({"container": web})));
    let lines = json!([[1, "one\n"], [1, "two\n"], [1, "three\n"]]);
    let ended =
        json!({"seq": 1, "at_ms": 1, "event": "exec-exited", "stream": "T1", "exit_code": 0});
    script.push(
        json!({"on": "events", "repeat": true, "frames": [{"ok": {"done": {}}}, {"event": ended}]})
            .to_string(),
    );
    let bytes = json!({"on": "stream", "when": {"stream": "T1"}, "repeat": true, "frames": lines});
    script.push(bytes.to_string());
    Scripted::new(tag, &script)
}

#[test]
fn a_reader_that_leaves_ends_the_run_at_once_with_a_broken_pipes_code() {
    let s = writes("head");
    for args in [
        &["logs", "-f", "web"][..],
        &["logs", "web"],
        &["-o", "json", "logs", "web"],
        &["exec", "web", "yes"],
    ] {
        let (mut out, mut err) = (Head::new(1), Vec::new());
        assert_eq!(s.runs(args, &mut out, &mut err), 141, "{args:?}");
        assert!(out.read.contains("one") && !out.read.contains("two"));
        assert_eq!(String::from_utf8(err).unwrap(), "", "quietly: {args:?}");
    }
    // What `run` made goes on without its reader, as under Docker, and is said to.
    let (mut out, mut err) = (Head::new(1), Vec::new());
    let args = ["run", "--name", "web", "alpine", "yes"];
    assert_eq!(s.runs(&args, &mut out, &mut err), 141);
    let err = String::from_utf8(err).unwrap();
    assert_eq!(err, "  web still runs. End it: dzc stop web\n");
    assert!(s.asked("container.remove").is_empty());
}

#[test]
fn an_output_that_cannot_be_written_is_said_and_never_0() {
    let s = writes("full");
    let said = "not all of web's output came: it could not be written: the disk is full";
    for (args, exit) in [
        (&["logs", "web"][..], 10),
        (&["-o", "json", "logs", "web"], 10),
        (&["exec", "web", "yes"], 126),
        (&["run", "--name", "web", "alpine", "yes"], 126),
    ] {
        let mut err = Vec::new();
        assert_eq!(s.runs(args, &mut Full, &mut err), exit, "{args:?}");
        let err = String::from_utf8(err).unwrap();
        assert!(err.contains(said) || args[0] == "-o", "{args:?}: {err}");
        assert_eq!(err.contains("web still runs"), args[0] == "run", "{err}");
    }
}

#[test]
fn a_quiet_follow_notices_that_its_reader_left() {
    let web = container("web", "running", json!({}));
    let mut script = known(&web).to_vec();
    // A ticket with no bytes in the script: the stream stays open and says nothing.
    script.push(always("container.logs", json!({"stream": "T9"})));
    let mut s = Scripted::new("head-quiet", &script);
    s.gone = true;
    assert_eq!(s.dzc(&["logs", "-f", "web"]).0, 141);
    // The engine's own, which end as they always did.
    s.home_file(
        "containers/logs/engine.log",
        "2026-12-29T08:28:19.121Z starting\n",
    );
    assert_eq!(s.dzc(&["engine", "logs", "-f"]).0, 0);
    assert_eq!(s.dzc(&["status", "-w"]).0, 0);
}

#[test]
fn a_terminal_is_not_fed_from_a_pipe() {
    let mut s = writes("tty");
    for (args, verb) in [
        (&["exec", "-it", "web", "cat"][..], "exec"),
        (&["run", "--rm", "-it", "alpine", "cat"], "run"),
    ] {
        let (code, _, err) = s.dzc(args);
        assert_eq!(code, 2, "{err}");
        assert!(err.contains("the input here is not a terminal"), "{err}");
        assert!(err.contains(&format!("leave out -t: `{verb} -i`")), "{err}");
    }
    assert!(s.engine.ops().is_empty(), "nothing was asked for");
    // Detached, no one types; with only one of the two flags there is nothing to wait for.
    assert_eq!(s.dzc(&["run", "-dit", "--name", "web", "alpine"]).0, 0);
    s.term.stdin = true;
    s.typed = vec![(Duration::from_secs(5), b'x')];
    let (code, _, err) = s.dzc(&["exec", "-it", "web", "cat"]);
    assert_eq!(code, 0, "{err}");
}

/// The container `web` that runs and writes nothing, whatever is asked of it.
fn quiet(tag: &str, more: &[String]) -> Scripted {
    let mut script = known(&container("web", "running", json!({}))).to_vec();
    script.extend_from_slice(more);
    // A ticket with no bytes in the script: the stream stays open.
    for op in ["container.logs", "container.exec", "container.attach"] {
        script.push(always(op, json!({"stream": "T9"})));
    }
    Scripted::new(tag, &script)
}

/// The size is only for a session with a terminal: whoever is asked it may be slow to say it, and is asked at every turn.
#[test]
fn the_terminals_size_is_asked_only_for_a_session_with_a_terminal() {
    let mut s = quiet("sizes", &[]);
    s.presses = vec![Duration::from_millis(600)];
    assert_eq!(s.dzc(&["logs", "-f", "web"]).0, 0);
    let s = writes("sizes-exec");
    assert_eq!(s.dzc(&["exec", "web", "ls"]).0, 0);
    assert_eq!(s.sized.get(), 0);
}

/// Told to end while the terminal is raw: it is put right first, and the exit code is the signal's.
#[test]
fn a_session_that_is_told_to_end_leaves_its_terminal_as_it_was() {
    for (signal, code) in [
        (Signal::Terminate, 143),
        (Signal::Interrupt, 130),
        (Signal::HangUp, 129),
    ] {
        let mut s = quiet(&format!("told-{code}"), &[]);
        s.term.stdin = true;
        s.typed = vec![(Duration::from_secs(5), b'x')];
        s.told = vec![(Duration::from_millis(300), signal)];
        let since = Instant::now();
        assert_eq!(s.dzc(&["exec", "-it", "web", "sh"]).0, code);
        assert!(since.elapsed() < Duration::from_secs(4), "{signal:?}");
        assert!(!s.raw.load(Ordering::SeqCst), "{signal:?}");
    }
}

/// A terminal that has gone, of which no hang-up is heard (`nohup`): it takes nothing any more, or has no size any more when
/// nothing is written. The program is told, as with a hang-up.
#[test]
fn a_session_ends_with_the_terminal_it_is_on() {
    let web = container("web", "running", json!({}));
    let more = [
        always("container.create", json!({"container": web})),
        always("container.start", json!({"container": web})),
        always("container.signal", json!({"done": {}})),
    ];
    for args in [
        &["run", "-t", "--name", "web", "alpine", "x"][..],
        &["exec", "-t", "web", "x"],
    ] {
        let since = Instant::now();
        let mut s = quiet(&format!("gone-{}", args[0]), &more);
        (s.term.stdout, s.size, s.sizes) = (true, Some((80, 24)), 4);
        // Whatever else is missed, the test ends.
        s.told = vec![(Duration::from_secs(4), Signal::Terminate); 2];
        assert_eq!(s.dzc(args).0, 129, "{args:?}");
        // macOS goes on saying its size while its session lives.
        (s.sizes, s.gone) = (usize::MAX, true);
        assert_eq!(s.dzc(args).0, 129, "{args:?}");
        assert_eq!(
            s.asked("container.signal").len(),
            2 * usize::from(args[0] == "run")
        );
        let mut s = writes(&format!("refuses-{}", args[0]));
        (s.term.stdout, s.size) = (true, Some((80, 24)));
        assert_eq!(s.runs(args, &mut Full, &mut Vec::new()), 129, "{args:?}");
        assert!(since.elapsed() < Duration::from_secs(8), "{args:?}");
    }
}

/// `stty rows 0 cols 0`: the session goes on, and its container keeps the size it had.
#[test]
fn a_terminal_that_is_set_to_no_size_is_still_there() {
    let mut s = quiet("no-size", &[always("stream.resize", json!({"done": {}}))]);
    (s.term.stdin, s.size, s.no_size_after) = (true, Some((80, 24)), 4);
    s.typed = vec![(Duration::from_secs(5), b'x')];
    s.told = vec![(Duration::from_millis(1500), Signal::Terminate)];
    assert_eq!(s.dzc(&["exec", "-it", "web", "x"]).0, 143);
    let sizes = s.asked("stream.resize").into_iter();
    assert!(sizes.map(|r| r["cols"].clone()).all(|cols| cols == 80));
}

/// The same where only its input is the terminal (`run -it x | tee log`): a raw terminal ends only when it goes. macOS goes on
/// saying the size.
#[test]
fn a_session_ends_with_the_terminal_that_is_typed_at() {
    let web = container("web", "running", json!({}));
    let more = [
        always("container.create", json!({"container": web})),
        always("container.start", json!({"container": web})),
        always("container.signal", json!({"done": {}})),
    ];
    for args in [
        &["run", "-it", "--name", "web", "alpine", "x"][..],
        &["exec", "-it", "web", "x"],
    ] {
        let mut s = quiet(&format!("typed-{}", args[0]), &more);
        (s.term.stdin, s.size) = (true, Some((80, 24)));
        s.told = vec![(Duration::from_secs(4), Signal::Terminate); 2];
        assert_eq!(s.dzc(args).0, 129, "{args:?}");
        assert!(!s.raw.load(Ordering::SeqCst), "{args:?}");
    }
}

/// `kill` of an attached run is its program's to act on, by the signal it was.
#[test]
fn a_run_passes_on_the_signal_it_was_sent() {
    let web = container("web", "running", json!({}));
    let more = [
        always("container.create", json!({"container": web})),
        always("container.start", json!({"container": web})),
        always("container.signal", json!({"done": {}})),
    ];
    let mut s = quiet("passes", &more);
    s.told = vec![(Duration::from_millis(200), Signal::Terminate)];
    // Nobody ends the program here: the engine that hangs up ends the run.
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(900));
            s.engine.hang_up();
        });
        let (code, _, err) = s.dzc(&["run", "alpine", "x"]);
        assert_eq!(code, 126, "{err}");
        assert!(!err.contains("Ctrl-C"), "{err}");
    });
    assert_eq!(s.asked("container.signal")[0]["signal"], "SIGTERM");
}

/// The terminal of `run -it` is closed: the program is told so, as by Docker's client, and the run ends.
#[test]
fn a_run_whose_terminal_closes_tells_its_program() {
    let web = container("web", "running", json!({}));
    let more = [
        always("container.create", json!({"container": web})),
        always("container.start", json!({"container": web})),
        always("container.signal", json!({"done": {}})),
    ];
    for flags in ["-it", "-i"] {
        let mut s = quiet(&format!("closes{flags}"), &more);
        s.term.stdin = true;
        s.typed = vec![(Duration::from_secs(5), b'x')];
        s.told = vec![(Duration::from_millis(300), Signal::HangUp)];
        let (code, _, err) = s.dzc(&["run", "--rm", flags, "alpine", "sh"]);
        assert_eq!(code, 129, "{err}");
        assert!(
            err.contains("web still runs. End it: dzc stop web"),
            "{err}"
        );
        let told = s.asked("container.signal");
        assert_eq!((told.len(), &told[0]["signal"]), (1, &json!("SIGHUP")));
    }
}

/// An engine that made the command and says no more, as one whose machine hangs.
#[test]
fn a_command_of_which_nothing_comes_from_an_engine_that_does_not_answer_ends() {
    let silent = json!({"on": "stream.resize", "repeat": true, "frames": []}).to_string();
    let mut s = quiet("hung", &[silent]);
    s.size = Some((80, 24));
    let since = Instant::now();
    let (code, _, err) = s.dzc(&["exec", "web", "ls"]);
    assert_eq!(code, 10, "{err}");
    assert!(since.elapsed() < Duration::from_secs(20));
    let told = "  the containers engine does not answer. Waiting 3 s for it; Ctrl-C ends that\n";
    assert!(err.starts_with(told), "{err}");
    assert!(err.contains("what ran in web may still run"), "{err}");
}

/// A program that ignores Ctrl-C: the first press tells it, and says so; the second leaves it and says what runs on.
#[test]
fn ctrl_c_twice_leaves_a_program_that_ignores_it_and_names_it() {
    let web = container("web", "running", json!({}));
    let mut script = known(&web).to_vec();
    script.push(always("container.create", json!({"container": web})));
    script.push(always("container.start", json!({"container": web})));
    script.push(always("container.signal", json!({"done": {}})));
    // A ticket with no bytes in the script: its output stays open.
    script.push(always("container.attach", json!({"stream": "T9"})));
    let mut s = Scripted::new("ctrl-c", &script);
    // The second long after the engine had answered for the first.
    s.presses = [100, 3000].map(Duration::from_millis).to_vec();
    let (code, _, err) = s.dzc(&["run", "--rm", "alpine", "trap"]);
    assert_eq!(code, 130);
    assert_eq!(
        err,
        "  web was told to end (Ctrl-C) and has not yet. Press it again to leave it running\n  \
         web still runs. End it: dzc stop web\n"
    );
    assert_eq!(s.asked("container.signal").len(), 1, "told once");
    assert!(s.asked("container.remove").is_empty());
}

/// `exec web <what>` on an engine whose stream says `said`; how long it took too.
fn exec_said(tag: &str, stream: serde_json::Value) -> (u8, String, Duration) {
    let web = container("web", "running", json!({}));
    let mut script = known(&web).to_vec();
    script.push(always("container.exec", json!({"stream": "T1"})));
    script.push(stream.to_string());
    let s = Scripted::new(tag, &script);
    let since = std::time::Instant::now();
    let (code, _, err) = s.dzc(&["exec", "web", "nope"]);
    (code, err, since.elapsed())
}

/// The engine says nothing of how a program ended that it could not start, so nothing is waited for.
#[test]
fn a_program_that_is_not_there_is_said_at_once() {
    let said =
        "unable to start container process: exec: \"nope\": executable file not found in $PATH\n";
    let raw = json!({"on": "stream", "when": {"stream": "T1"}, "raw": said});
    let (code, err, took) = exec_said("nope", raw);
    assert_eq!((code, err.as_str()), (127, said));
    assert!(took < Duration::from_secs(2), "{took:?}");
}

/// Output that ended and no word of the command's end: said, never a bare 126.
#[test]
fn an_engine_that_does_not_say_how_a_command_ended_is_said() {
    let out = json!({"on": "stream", "when": {"stream": "T1"}, "frames": [[1, "hi\n"]]});
    let (code, err, _) = exec_said("mute", out);
    assert_eq!(code, 126);
    let waits = "waiting for the containers engine to say how the command ended… (5s)\n";
    assert!(err.contains(waits), "{err}");
    assert!(
        err.contains("the engine did not say how the command in web ended")
            && err.contains("fix: dzc doctor"),
        "{err}"
    );
}

/// The output of `web` as its log has it, and the exit code and standard error of `logs`.
fn logged(tag: &str, stream: serde_json::Value) -> (u8, String, String) {
    let mut script = known(&container("web", "running", json!({}))).to_vec();
    script.push(always("container.logs", json!({"stream": "T1"})));
    script.push(stream.to_string());
    Scripted::new(tag, &script).dzc(&["logs", "web"])
}

#[test]
fn a_log_that_breaks_off_is_an_error_and_what_came_is_shown() {
    // The head of a piece of nine bytes, and four of them.
    let half = "\u{1}\0\0\0\0\0\0\u{9}half";
    let half = json!({"on": "stream", "when": {"stream": "T1"}, "raw": half});
    let (code, out, err) = logged("log-half", half);
    assert_eq!((code, out.as_str()), (10, "half"), "{err}");
    let said = "not all of web's output came: it ended in the middle of a piece";
    assert!(err.contains(said) && err.lines().count() == 1, "{err}");
}

const BROKE: &str =
    "the connection to the program broke, and the rest of its output is missing here";

/// `exec web x` with `code` for its end, and with `-t` if `tty`; `stream`: what a line of the script says that it writes.
fn executed(
    tag: &str,
    tty: bool,
    code: i32,
    stream: (&str, serde_json::Value),
) -> (u8, String, String) {
    let mut script = known(&container("web", "running", json!({}))).to_vec();
    script.push(always("container.exec", json!({"stream": "T1"})));
    script.push(json!({"on": "stream", "when": {"stream": "T1"}, stream.0: stream.1}).to_string());
    let ended =
        json!({"seq": 1, "at_ms": 1, "event": "exec-exited", "stream": "T1", "exit_code": code});
    script.push(
        json!({"on": "events", "repeat": true, "frames": [{"ok": {"done": {}}}, {"event": ended}]})
            .to_string(),
    );
    let args: &[&str] = match tty {
        true => &["exec", "-t", "web", "x"],
        false => &["exec", "web", "x"],
    };
    Scripted::new(tag, &script).dzc(args)
}

/// The engine's word that a stream broke: a frame of its own kind, a last sentence on standard error, or one at the end of a
/// terminal's output. 255 is the engine's own code for it, and a 0 may have been told before.
#[test]
fn a_stream_that_the_engine_says_broke_is_an_error_and_its_words_are_shown() {
    let lost = "\r\ndoze-containers: a panic\r\ndoze: perhaps the last bytes of output are missing here.\r\n";
    let fixed = format!("doze-containers: {BROKE}\n");
    let shapes = [
        (3, "doze-containers: a panic", "a panic"),
        (2, lost, "a panic"),
        (2, &fixed, BROKE),
    ];
    for (n, (kind, last, why)) in shapes.into_iter().enumerate() {
        let said = format!("error[DZ0411]: web was cut off: {why}\n");
        let shown = if kind == 2 { last } else { "" };
        for (code, exit) in [(0, 126), (255, 126), (3, 3)] {
            let frames = json!([[1, "one\n"], [kind, last]]);
            let got = executed(
                &format!("broke-{n}-{code}"),
                false,
                code,
                ("frames", frames),
            );
            assert_eq!(got, (exit, "one\n".to_owned(), format!("{shown}{said}")));
        }
        if kind == 2 {
            let raw = format!("one\r\n\r\n{}\r\n", last.trim());
            let got = executed(&format!("broke-tty-{n}"), true, 0, ("raw", json!(raw)));
            assert_eq!(got, (126, raw, said));
        }
    }
    let frames =
        json!({"on": "stream", "when": {"stream": "T1"}, "frames": [[1, "one\n"], [3, "a panic"]]});
    let said = "error[DZ0411]: web was cut off: a panic\n";
    assert_eq!(
        logged("broke-log", frames),
        (10, "one\n".to_owned(), said.to_owned())
    );
}

/// A program whose lines begin as the engine's do is a program like any other, at its end and in the middle.
#[test]
fn a_program_that_writes_like_the_engine_keeps_its_code_and_its_lines() {
    for (n, own) in [
        "doze-containers: listening on /run/x\n",
        "doze-containers: cannot start\n  because: the disk is full\n  fix: make room\n",
        "doze: 3 bytes of output are missing here.\n",
    ]
    .into_iter()
    .enumerate()
    {
        for (m, frames) in [json!([[1, "a\n"], [2, own]]), json!([[2, own], [1, "a\n"]])]
            .into_iter()
            .enumerate()
        {
            let expected = (0, "a\n".to_owned(), own.to_owned());
            let got = executed(
                &format!("own-{n}-{m}"),
                false,
                0,
                ("frames", frames.clone()),
            );
            assert_eq!(got, expected);
            let log = json!({"on": "stream", "when": {"stream": "T1"}, "frames": frames});
            assert_eq!(logged(&format!("own-log-{n}-{m}"), log), expected);
        }
        let raw = format!("a\r\n{}", own.replace('\n', "\r\n"));
        let got = executed(&format!("own-tty-{n}"), true, 0, ("raw", json!(raw)));
        assert_eq!(got, (0, raw.clone(), String::new()));
        assert_eq!(
            logged_tty(&format!("own-tty-log-{n}"), &raw),
            (0, raw, String::new())
        );
    }
}

fn logged_tty(tag: &str, raw: &str) -> (u8, String, String) {
    let web = container("web", "running", json!({"request": {"tty": true}}));
    let mut script = known(&web).to_vec();
    script.push(always("container.logs", json!({"stream": "T1"})));
    script.push(json!({"on": "stream", "when": {"stream": "T1"}, "raw": raw}).to_string());
    Scripted::new(tag, &script).dzc(&["logs", "web"])
}

/// A log is not told of its own break: the words for an earlier one are in it, and it is whole.
#[test]
fn a_log_that_ends_with_an_earlier_break_has_output_missing() {
    let raw = "one\r\n\r\ndoze-containers: a panic\r\ndoze: perhaps the last bytes of output are missing here.\r\n";
    let (code, out, _) = logged_tty("lost-tty-log", raw);
    assert_eq!((code, out.as_str()), (11, raw));
    let mut frames = vec![json!([1, "one\r\n"])];
    let lines = raw.split_inclusive('\n').skip(1);
    frames.extend(lines.map(|line| json!([2, line])));
    let log = json!({"on": "stream", "when": {"stream": "T1"}, "frames": frames});
    assert_eq!(logged("lost-log", log).0, 11);
}

#[test]
fn a_log_whose_engine_goes_away_is_an_error() {
    let mut script = known(&container("web", "running", json!({}))).to_vec();
    // Open until the engine ends it.
    script.push(always("container.logs", json!({"stream": "T9"})));
    let s = Scripted::new("log-gone", &script);
    let engine = &s.engine;
    let (code, _, err) = std::thread::scope(|scope| {
        scope.spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            engine.hang_up();
        });
        s.dzc(&["logs", "-f", "web"])
    });
    let said = "not all of web's output came: the containers engine went away";
    assert_eq!(code, 10, "{err}");
    assert!(err.contains(said) && err.lines().count() == 1, "{err}");
}

#[test]
fn a_log_with_a_loss_in_it_is_shown_and_does_not_end_with_0() {
    let loss = "doze: 500 bytes of output are missing here. They were printed while no engine ran, and only the last 1 MiB is kept then.\n";
    let lines = json!([[1, "one\n"], [2, loss], [1, "two\n"]]);
    let lines = json!({"on": "stream", "when": {"stream": "T1"}, "frames": lines});
    let (code, out, err) = logged("log-loss", lines);
    assert_eq!((code, out.as_str()), (11, "one\ntwo\n"), "{err}");
    let said = "some of web's output is missing from its log, which says where";
    assert!(err.starts_with(loss) && err.contains(said), "{err}");
    assert_eq!(err.lines().count(), 2, "{err}");
}

#[test]
fn an_input_that_breaks_is_not_one_that_ends() {
    let mut script = known(&container("web", "running", json!({}))).to_vec();
    // Open until the input is closed.
    script.push(always("container.exec", json!({"stream": "T9"})));
    let ended =
        json!({"seq": 1, "at_ms": 1, "event": "exec-exited", "stream": "T9", "exit_code": 0});
    script.push(
        json!({"on": "events", "repeat": true, "frames": [{"ok": {"done": {}}}, {"event": ended}]})
            .to_string(),
    );
    let mut s = Scripted::new("input-breaks", &script);
    assert_eq!(s.dzc(&["exec", "-i", "web", "cat"]).0, 0);
    s.input_breaks = true;
    let (code, _, err) = s.dzc(&["exec", "-i", "web", "cat"]);
    assert_eq!(code, 126, "{err}");
    let said = "not all of the input went to web: the disk is gone";
    assert!(err.contains(said), "{err}");
}
