//! A command in a container: what the engine is asked, and the lines of shell it runs under, run here by this system's
//! own `/bin/sh` with the engine's framing between.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

fn frame(which: u8, body: &[u8]) -> Vec<u8> {
    let mut f = vec![which, 0, 0, 0];
    f.extend(u32::try_from(body.len()).unwrap().to_be_bytes());
    f.extend_from_slice(body);
    f
}

fn carry(which: u8, mut from: impl Read + Send + 'static, mut to: UnixStream) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            if to.write_all(&frame(which, &buf[..n])).is_err() {
                return;
            }
        }
    });
}

/// `command` as [`run`] has the engine run it, for at most `limit`; `cut`: the engine hangs up after so long.
fn ran(command: &str, limit: Duration, cut: Option<Duration>) -> Result<(), Ended> {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let mut sh = Command::new("/bin/sh")
        .args(["-c", UNDER, "doze", command, ENDED])
        .env("PASSWORD", "pa55word")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = sh.stdin.take().unwrap();
    carry(1, sh.stdout.take().unwrap(), theirs.try_clone().unwrap());
    carry(2, sh.stderr.take().unwrap(), theirs.try_clone().unwrap());
    let mut input = theirs.try_clone().unwrap();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut input, &mut stdin);
    });
    if let Some(after) = cut {
        std::thread::spawn(move || {
            std::thread::sleep(after);
            let _ = theirs.shutdown(Shutdown::Both);
        });
    }
    let got = read(ours, limit);
    let _ = sh.wait();
    got
}

const LONG: Duration = Duration::from_secs(20);

#[test]
fn it_ends_with_the_commands_own_code_and_last_words() {
    assert_eq!(ran("echo made; true", LONG, None), Ok(()));
    let code = |code, said: &str| {
        Err(Ended::Code {
            code,
            said: said.into(),
        })
    };
    assert_eq!(
        ran("echo a; echo no role >&2; exit 3", LONG, None),
        code(3, "no role\n")
    );
    // With nothing on standard error, what it said on the other; also with no line's end.
    assert_eq!(ran("printf no; exit 1", LONG, None), code(1, "no\n"));
    assert_eq!(
        ran("no-such-program-here 2>/dev/null", LONG, None),
        code(127, "\n")
    );
    // It reads nothing: its standard input is empty, not the stream.
    assert_eq!(ran("cat; exit 4", LONG, None), code(4, "\n"));
}

#[test]
fn one_that_does_not_end_is_killed_at_its_limit() {
    let dir = std::env::temp_dir().join(format!("dzd-exec-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pid = dir.join("pid");
    let began = Instant::now();
    let command = format!(
        "echo $$ > '{}'; echo waiting >&2; while :; do sleep 0.1; done",
        pid.display()
    );
    let got = ran(&command, Duration::from_millis(700), None);
    assert_eq!(
        got,
        Err(Ended::Late {
            said: "waiting\n".into()
        })
    );
    assert!(began.elapsed() < Duration::from_secs(10));
    let pid = std::fs::read_to_string(&pid).unwrap();
    let alive = Command::new("/bin/kill")
        .args(["-0", pid.trim()])
        .output()
        .unwrap();
    assert!(!alive.status.success(), "{pid} runs on");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_stream_that_ends_without_the_code_was_cut_off() {
    let got = ran("sleep 5", LONG, Some(Duration::from_millis(300)));
    assert!(matches!(got, Err(Ended::Cut(_))), "{got:?}");
}

#[test]
fn a_password_a_long_line_was_cut_in_is_not_said() {
    let mut out = Output::default();
    let long = format!("{}pa55word", "x".repeat(Tail::MOST - 3));
    assert_eq!(out.took(&frame(1, long.as_bytes())), None);
    assert_eq!(out.said(), "");
    // A line of the one output between two halves of the other's.
    let mut out = Output::default();
    for (which, body) in [(2, "pa55"), (1, "between\n"), (2, "word")] {
        out.took(&frame(which, body.as_bytes()));
    }
    assert_eq!(out.said(), "pa55word");
}

/// What the engine is asked: the values as environment, and in no argument. A container that is asleep is not woken.
#[test]
fn the_values_are_the_execs_environment_and_nothing_else() {
    let view = |phase: &str| {
        json!({"ok": {"container": {"id": "5ea7", "name": "shared-db", "image": "a",
            "image_digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": phase,
            "created_ms": 1, "request": {}, "sleep": {"rule": "never"}}}})
    };
    let env = || vec!["STACK=shop".to_owned(), "PASSWORD=pa55word".to_owned()];
    let with = |tag: &str, phase: &str, out: Value| {
        let dir = std::env::temp_dir().join(format!("dze-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let script = [
            json!({"hello": {"proto": 1, "version": "0.1.0"}}),
            json!({"on": "container.inspect", "frames": [view(phase)]}),
            json!({"on": "container.exec", "frames": [{"ok": {"stream": "T1"}}]}),
            json!({"on": "stream", "when": {"stream": "T1"}, "frames": out}),
        ];
        let script: Vec<String> = script.iter().map(Value::to_string).collect();
        let fake = FakeEngine::start(&dir, &script.join("\n")).unwrap();
        let got = run(fake.socket(), "shared-db", "make $STACK", env(), LONG);
        let sent = fake.seen();
        drop(fake);
        let _ = std::fs::remove_dir_all(&dir);
        (got, sent)
    };
    let (got, sent) = with(
        "awake",
        "running",
        json!([[2, "no\n"], [1, "\ndoze-command-ended 2\n"]]),
    );
    assert_eq!(
        got,
        Err(Ended::Code {
            code: 2,
            said: "no\n".into()
        })
    );
    let exec = sent.iter().find(|l| l.contains("container.exec")).unwrap();
    let exec: Value = serde_json::from_str(exec).unwrap();
    assert_eq!(exec["env"], json!(env()));
    assert!(!exec["argv"].to_string().contains("pa55word"));
    assert_eq!(exec["argv"][4], "make $STACK");
    for phase in ["asleep", "exited", "created"] {
        let (got, sent) = with(phase, phase, json!([]));
        assert!(matches!(got, Err(Ended::Cut(_))), "{phase}: {got:?}");
        assert!(
            sent.iter().all(|l| !l.contains("container.exec")),
            "{phase}"
        );
    }
}
