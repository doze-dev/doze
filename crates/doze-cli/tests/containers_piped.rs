//! The containers' commands with no terminal at all (a CI job, cron, an app, an agent): the built `doze` in a session of its
//! own against the scripted engine. What a run costs there is not seen by hand, for a terminal answers what a program would
//! else be started for.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;

use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// How much the command writes.
const MB: usize = 20;

fn engine(run: &Path) -> FakeEngine {
    let id = "a".repeat(64);
    let web = json!({
        "id": id, "name": "web", "image": "alpine", "phase": "running", "created_ms": 1, "request": {},
        "image_digest": format!("sha256:{}", "b".repeat(64)), "sleep": {"rule": "default"},
    });
    let always = |op: &str, ok: Value| json!({"on": op, "repeat": true, "frames": [{"ok": ok}]});
    let status = json!({"vm": "awake", "footprint_bytes": 0, "running": 1, "version": "0.1.11"});
    let ended =
        json!({"seq": 1, "at_ms": 1, "event": "exec-exited", "stream": "T1", "exit_code": 0});
    let frames: Vec<Value> = vec![json!([1, "x".repeat(4096)]); MB * 256];
    let script = [
        json!({"hello": {"proto": 1, "version": "0.1.11"}}),
        always("container.inspect", json!({"container": web})),
        always("engine.status", json!({"engine": status})),
        always("container.exec", json!({"stream": "T1"})),
        json!({"on": "events", "repeat": true, "frames": [{"ok": {"done": {}}}, {"event": ended}]}),
        json!({"on": "stream", "when": {"stream": "T1"}, "repeat": true, "frames": frames}),
    ];
    FakeEngine::start(run, &script.map(|l| l.to_string()).join("\n")).unwrap()
}

#[test]
fn much_output_without_a_terminal_starts_no_program_and_is_quick() {
    let sb = fixture::Sandbox::new("piped");
    let (run, bin) = (sb.project().join("run"), sb.project().join("bin"));
    let (started, out) = (sb.project().join("started"), sb.project().join("out"));
    let _engine = engine(&run);
    // Every program that could tell a terminal's size, and a note of each start.
    std::fs::create_dir_all(&bin).unwrap();
    for name in ["tput", "stty", "sh"] {
        let note = format!("#!/bin/sh\necho {name} >> '{}'\n", started.display());
        doze_os::fs::write_script(&bin.join(name), &note).unwrap();
    }
    // With a terminal in the container this one's size is asked for at every turn, and the bytes come as they are.
    for (tty, size) in [(None, MB << 20), (Some("-t"), (MB << 20) + MB * 256 * 8)] {
        let used = run_it(&sb, (&run, &bin, &out), tty);
        assert_eq!(std::fs::metadata(&out).unwrap().len(), size as u64);
        let started = std::fs::read_to_string(&started).unwrap_or_default();
        assert_eq!(started.lines().count(), 0, "programs were started");
        // A second or so of a processor in a debug build; two programs for each piece took nine.
        assert!(used < Duration::from_secs(4), "{used:?}");
    }
}

/// Times what it is given and writes that to the file `$0`: its own time and, on the second line, what it started used of a
/// processor. That does not grow with what else the machine does, as the clock does.
const TIMED: &str = r#""$@"; code=$?; times > "$0"; exit $code"#;

/// The processor time `exec web cat big` takes with every program it starts, its output in the last of these.
fn run_it(
    sb: &fixture::Sandbox,
    (run, bin, out): (&Path, &Path, &Path),
    tty: Option<&str>,
) -> Duration {
    let times = sb.project().join("times");
    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.args(["-c", TIMED])
        .arg(&times)
        .arg(fixture::program::BUILT)
        .envs(fixture::program::own(&sb.home()))
        .args(["containers", "exec"])
        .args(tty)
        .args(["web", "cat", "big"])
        .env("DOZE_CONTAINERS_RUN", run)
        .env("PATH", bin)
        .current_dir(sb.project())
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(out).unwrap())
        .stderr(Stdio::null());
    let since = Instant::now();
    let mut child = doze_os::detach::spawn_detached_child(cmd).unwrap();
    let ended = loop {
        if let Some(ended) = child.try_wait().unwrap() {
            break ended;
        }
        // Only against a hang.
        if since.elapsed() > Duration::from_secs(180) {
            child.kill().unwrap();
            panic!("not over after three minutes");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(ended.code(), Some(0));
    let times = std::fs::read_to_string(times).unwrap();
    let of_children = times.lines().nth(1).unwrap();
    of_children.split_whitespace().map(minutes).sum()
}

/// `0m1.25s` as the shell writes a time.
fn minutes(said: &str) -> Duration {
    let (m, s) = said.strip_suffix('s').unwrap().split_once('m').unwrap();
    Duration::from_secs(60 * m.parse::<u64>().unwrap())
        + Duration::from_secs_f64(s.replace(',', ".").parse().unwrap())
}
