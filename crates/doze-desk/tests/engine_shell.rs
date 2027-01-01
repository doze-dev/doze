//! A container's shell through the hub, against an engine on a real socket: bash tried first and sh when the image
//! has none, the stream's bytes carried both ways, the size sent, and how it ended from the engine's events.
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use doze_containers_client::StreamTicket;
use doze_containers_client::control::{Event, EventKind};
use doze_containers_client::fake::FakeEngine;
use doze_desk::containers::Reach;
use doze_desk::containers::fixtures::day;
use doze_desk::containers::shell::{ShellIn, ShellOut};
use doze_desk::{EngineSource, Hub, Options};
use serde_json::{Value, json};

/// A folder of its own for each engine, whatever `name` says: the tests run side by side, and an engine started in
/// another's folder takes its socket.
fn run_dir(name: &str) -> PathBuf {
    static NTH: AtomicUsize = AtomicUsize::new(0);
    let nth = NTH.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dzs-{}-{nth}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn line(on: &str, when: Value, frames: Value) -> String {
    json!({"on": on, "when": when, "frames": frames, "repeat": true}).to_string()
}

/// An engine with the day's containers, whose `container.exec` answers `exec`, and whose stream `T1` carries `raw`.
fn script(exec: &[String], raw: &str) -> String {
    let s = day();
    let mut lines = vec![
        json!({"hello": {"proto": 1, "version": "0.1.2"}}).to_string(),
        line(
            "engine.status",
            json!({}),
            json!([{"ok": {"engine": s.engine}}]),
        ),
        line(
            "container.list",
            json!({}),
            json!([{"ok": {"containers": s.containers.iter().map(|c| &c.view).collect::<Vec<_>>()}}]),
        ),
        line("image.list", json!({}), json!([{"ok": {"images": []}}])),
        line("volume.list", json!({}), json!([{"ok": {"volumes": []}}])),
        line(
            "disk.usage",
            json!({}),
            json!([{"ok": {"disk": {"images_bytes": 1, "containers_bytes": 2, "volumes_bytes": 3,
                "build_cache_bytes": 0, "logs_bytes": 4, "reclaimable_bytes": 0}}}]),
        ),
        line(
            "disk.reclaim",
            json!({}),
            json!([{"ok": {"reclaimed": {"dry_run": true, "images": [], "bytes": 0}}}]),
        ),
        line("events", json!({}), json!([{"ok": {"done": {}}}])),
        line("stats", json!({}), json!([{"ok": {"done": {}}}])),
        line("stream.resize", json!({}), json!([{"ok": {"done": {}}}])),
        json!({"on": "stream", "when": {"stream": "T1"}, "raw": raw}).to_string(),
    ];
    lines.extend(exec.iter().cloned());
    lines.join("\n")
}

fn hub(engine: &FakeEngine, run: &std::path::Path) -> Hub {
    let mut o = Options::new(run.join("home"));
    o.engine = EngineSource::Socket(engine.socket().to_owned());
    Hub::start(o)
}

fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn next(from: &async_channel::Receiver<ShellOut>) -> ShellOut {
    let start = Instant::now();
    loop {
        if let Ok(o) = from.try_recv() {
            return o;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "nothing came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn exited(code: i32) -> Value {
    let e = Event {
        seq: 9,
        at_ms: 1,
        kind: EventKind::ExecExited {
            stream: StreamTicket("T1".into()),
            exit_code: code,
            container: None,
        },
    };
    json!({ "event": e })
}

/// A shell without a prompt is open all the same: the page does not say "opening" until its first word.
#[test]
fn a_shell_that_says_nothing_opens() {
    let run = run_dir("quiet");
    let exec = line(
        "container.exec",
        json!({}),
        json!([{"ok": {"stream": "T2"}}]),
    );
    // Nothing is scripted for T2: the engine holds it open and silent.
    let engine = FakeEngine::start(&run, &script(&[exec], "")).unwrap();
    let h = hub(&engine, &run);
    until("connected", || h.engine().reach == Reach::Connected);
    let (link, asked) = (h.container_shell("blog-api-1", (100, 30)), Instant::now());
    assert_eq!(next(&link.from), ShellOut::Began("bash".into()));
    assert!(asked.elapsed() > Duration::from_secs(2), "it was not quiet");
}

/// Its end is told while the hub's connection is away, and nobody tells it again: the shell ends all the same.
#[test]
fn a_shell_that_ends_while_the_engine_is_away_ends_here_too() {
    let run = run_dir("away");
    let exec = line(
        "container.exec",
        json!({}),
        json!([{"ok": {"stream": "T2"}}]),
    );
    let engine = FakeEngine::start(&run, &script(&[exec], "")).unwrap();
    let h = hub(&engine, &run);
    until("connected", || h.engine().reach == Reach::Connected);
    let link = h.container_shell("blog-api-1", (100, 30));
    assert_eq!(next(&link.from), ShellOut::Began("bash".into()));
    engine.hang_up();
    assert_eq!(next(&link.from), ShellOut::Ended(None));
    until("connected again", || {
        h.engine().readings == 2 && h.engine().reach == Reach::Connected
    });
}

#[test]
fn bash_is_tried_first_then_sh_and_the_engine_says_how_it_ended() {
    let run = run_dir("sh");
    let exec = [
        line(
            "container.exec",
            json!({"argv": ["bash"]}),
            json!([{"err": {"code": "invalid", "message": "unable to start container process: exec: \"bash\": executable file not found in $PATH", "exit_code": 127}}]),
        ),
        line(
            "container.exec",
            json!({"argv": ["sh"]}),
            json!([{"ok": {"stream": "T1"}}]),
        ),
    ];
    let engine = FakeEngine::start(&run, &script(&exec, "# hello\r\n")).unwrap();
    let h = hub(&engine, &run);
    until("connected", || h.engine().reach == Reach::Connected);
    until("events followed", || engine.open("events") == 1);
    let link = h.container_shell("blog-api-1", (100, 30));
    assert_eq!(next(&link.from), ShellOut::Began("sh".into()));
    assert_eq!(next(&link.from), ShellOut::Bytes(b"# hello\r\n".to_vec()));
    assert_eq!(engine.push("events", &exited(3)), 1);
    assert_eq!(next(&link.from), ShellOut::Ended(Some(3)));
    let seen = engine.seen().join("\n");
    assert!(
        seen.contains(r#""argv":["bash"]"#) && seen.contains(r#""tty":true"#),
        "{seen}"
    );
    assert!(seen.contains("TERM=xterm-256color"), "{seen}");
    until("resized", || {
        engine.seen().iter().any(|l| {
            l.contains(r#""op":"stream.resize""#)
                && l.contains(r#""cols":100"#)
                && l.contains(r#""rows":30"#)
        })
    });
    // Keys after the end go nowhere and nothing breaks.
    let _ = link.to.send_blocking(ShellIn::Keys(b"ls\r".to_vec()));
    drop(link);
}

#[test]
fn an_image_with_no_shell_says_so_and_an_engine_that_never_says_the_code_still_ends() {
    let run = run_dir("none");
    let missing = |p: &str| {
        line(
            "container.exec",
            json!({"argv": [p]}),
            json!([{"err": {"code": "invalid", "message": format!("exec: \"{p}\": executable file not found in $PATH"), "exit_code": 127}}]),
        )
    };
    let engine = FakeEngine::start(&run, &script(&[missing("bash"), missing("sh")], "")).unwrap();
    let h = hub(&engine, &run);
    until("connected", || h.engine().reach == Reach::Connected);
    let link = h.container_shell("blog-api-1", (80, 24));
    let ShellOut::Failed(why) = next(&link.from) else {
        panic!("not refused")
    };
    assert!(
        why.starts_with("Its image has no shell (no bash or sh)"),
        "{why}"
    );

    let run = run_dir("quiet");
    let exec = [line(
        "container.exec",
        json!({}),
        json!([{"ok": {"stream": "T1"}}]),
    )];
    let engine = FakeEngine::start(&run, &script(&exec, "$ ")).unwrap();
    let h = hub(&engine, &run);
    until("connected", || h.engine().reach == Reach::Connected);
    let link = h.container_shell("blog-api-1", (80, 24));
    assert_eq!(next(&link.from), ShellOut::Began("bash".into()));
    assert_eq!(next(&link.from), ShellOut::Bytes(b"$ ".to_vec()));
    assert_eq!(next(&link.from), ShellOut::Ended(None));
}
