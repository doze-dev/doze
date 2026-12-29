//! A stack container's end against the scripted engine: put to sleep when its process is stopped (stopped instead by
//! an engine that cannot), and stopped at the daemon's end only while it sleeps. Each is a table over what the engine
//! says, and each is asked twice: the second time changes nothing.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use super::engine::stop_if_up;
use super::run::sleep_it;
use doze_containers_client::fake::FakeEngine;
use std::path::PathBuf;

const HELLO: &str = r#"{"hello": {"proto": 1, "version": "0.1.3"}}"#;
const NAME: &str = "post-mail";

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("dzs2-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn engine(s: &Scratch, lines: &[String]) -> FakeEngine {
    let mut all = vec![HELLO.to_owned()];
    all.extend_from_slice(lines);
    FakeEngine::start(&s.0.join("run"), &all.join("\n")).unwrap()
}

fn answer(op: &str, frame: &str) -> String {
    format!(r#"{{"on": "{op}", "frames": [{frame}]}}"#)
}

/// How long a container gets to stop is its own (its image's, or ten seconds), and the engine knows it: a limit named
/// here would stand in its place, and kill a database that asks for longer.
pub(super) fn names_no_limit(fake: &FakeEngine) {
    for line in fake.seen() {
        assert!(!line.contains("grace_secs"), "{line}");
    }
}

fn err(code: &str, message: &str) -> String {
    format!(r#"{{"err": {{"code": "{code}", "message": "{message}"}}}}"#)
}

fn view(phase: &str) -> String {
    format!(
        r#"{{"ok": {{"container": {{"id": "5ea7000000000000000000000000000000000000000000000000000000000000", "name": "{NAME}", "image": "nginx:alpine", "image_digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": "{phase}", "created_ms": 1, "request": {{}}, "sleep": {{"rule": "never"}}}}}}}}"#
    )
}

/// What `doze __container` does when its process is asked to stop, by what the engine answers `container.sleep`.
#[test]
fn a_stopped_process_puts_its_container_to_sleep() {
    let unknown = err(
        "invalid",
        "a frame that does not parse: unknown variant `container.sleep`, expected one of `cancel`",
    );
    let table: [(&str, String, &[&str]); 5] = [
        ("asleep now", view("asleep"), &["container.sleep"]),
        (
            "asleep already",
            err("unchanged", "asleep"),
            &["container.sleep"],
        ),
        (
            "not running",
            err("conflict", "not running"),
            &["container.sleep"],
        ),
        (
            "gone",
            err("not-found", "no such container"),
            &["container.sleep"],
        ),
        (
            "an older engine",
            unknown,
            &["container.sleep", "container.stop"],
        ),
    ];
    for (case, said, asked) in table {
        let s = Scratch::new("sleep");
        let stopped = answer("container.stop", &view("exited"));
        let fake = engine(&s, &[answer("container.sleep", &said), stopped]);
        sleep_it(fake.socket(), NAME).unwrap_or_else(|e| panic!("{case}: {e}"));
        assert_eq!(fake.ops(), asked, "{case}");
        names_no_limit(&fake);
    }
    let s = Scratch::new("sleep-bad");
    let fake = engine(
        &s,
        &[answer("container.sleep", &err("internal", "the agent"))],
    );
    assert!(
        sleep_it(fake.socket(), NAME).is_err(),
        "anything else is said"
    );
}

/// The daemon's end (or an instance taken out of the run): one up, asleep or awake, is stopped (awake with no process
/// of the stack's, it was woken behind its back); asked again, nothing more.
#[test]
fn one_up_is_stopped_and_only_once() {
    let table = [
        ("asleep", true),
        ("running", true),
        ("waking", true),
        ("dozing", true),
        ("exited", false),
        ("created", false),
    ];
    for (phase, stops) in table {
        let s = Scratch::new("stop");
        let first = answer("container.inspect", &view(phase));
        let again = answer(
            "container.inspect",
            &view(if stops { "exited" } else { phase }),
        );
        let stop = answer("container.stop", &view("exited"));
        let lines: Vec<String> = if stops {
            vec![first, stop, again]
        } else {
            vec![first, again]
        };
        let fake = engine(&s, &lines);
        stop_if_up(fake.socket(), NAME).unwrap();
        stop_if_up(fake.socket(), NAME).unwrap();
        let mut want = vec!["container.inspect"];
        if stops {
            want.push("container.stop");
        }
        want.push("container.inspect");
        assert_eq!(fake.ops(), want, "{phase}");
        names_no_limit(&fake);
    }
    let s = Scratch::new("stop-gone");
    let gone = answer("container.inspect", &err("not-found", "no such container"));
    let fake = engine(&s, &[gone]);
    stop_if_up(fake.socket(), NAME).unwrap();
    assert_eq!(fake.ops(), ["container.inspect"]);
}

/// `doze down --now`: what still runs there is killed, also while it is being stopped. One asleep has no
/// process, and is only stopped.
#[test]
fn one_that_takes_too_long_is_killed() {
    let table = [
        ("running", true),
        ("waking", true),
        ("dozing", true),
        ("asleep", false),
        ("exited", false),
        ("created", false),
    ];
    for (phase, kills) in table {
        let s = Scratch::new("kill");
        let first = answer("container.inspect", &view(phase));
        let kill = answer("container.signal", r#"{"ok": {"done": {}}}"#);
        let fake = engine(&s, &[first, kill]);
        super::engine::kill_if_up(fake.socket(), NAME).unwrap();
        let mut want = vec!["container.inspect"];
        if kills {
            want.push("container.signal");
            assert!(fake.seen().iter().any(|l| l.contains("SIGKILL")));
        }
        assert_eq!(fake.ops(), want, "{phase}");
    }
    // It ended by itself in between.
    let s = Scratch::new("kill-late");
    let first = answer("container.inspect", &view("running"));
    let kill = answer("container.signal", &err("conflict", "not running"));
    let fake = engine(&s, &[first, kill]);
    super::engine::kill_if_up(fake.socket(), NAME).unwrap();
}

/// `doze down --now` asks the engine for the short stop itself, and goes on although that one is not over.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_told_to_stop_now_has_two_seconds_in_the_engine() {
    use super::reset_tests::{DB, OURS, always, done, made, ours, planner, start};
    let s = super::reset_tests::Scratch::new("stopsoon");
    let p = planner(&s.0, DB);
    let mut up = made(OURS, "shop-db", &ours());
    up["ok"]["container"]["phase"] = "running".into();
    let answers = [
        always("container.inspect", &up),
        always("container.stop", &done()),
    ];
    let fake = start(&s.0, &answers);
    fake.hold("container.stop");
    super::stop_soon(&[p]).await;
    let stop = fake
        .seen()
        .into_iter()
        .find(|l| l.contains("container.stop"));
    let stop = stop.expect("the engine was asked before the stack's own stop begins");
    assert!(stop.contains(r#""grace_secs":2"#), "{stop}");
    fake.let_go("container.stop");
}

/// The stop that takes too long keeps its turn (`ends.rs`), and the kill does not wait for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_kill_does_not_wait_for_the_stop_it_cuts_short() {
    use super::reset_tests::{DB, OURS, always, done, made, ours, planner, start};
    let s = super::reset_tests::Scratch::new("cutshort");
    let p = planner(&s.0, DB);
    let mut up = made(OURS, "shop-db", &ours());
    up["ok"]["container"]["phase"] = "running".into();
    let fake = start(
        &s.0,
        &[
            always("container.inspect", &up),
            always("container.stop", &done()),
            always("container.signal", &done()),
        ],
    );
    fake.hold("container.stop");
    let all = [p];
    let stops = super::stop_all_left(&all);
    let cut = super::cut_short(&all);
    let since = std::time::Instant::now();
    tokio::select! {
        () = stops => panic!("nothing let the stop go"),
        () = cut => {}
    }
    assert!(since.elapsed() < std::time::Duration::from_secs(10));
    assert!(fake.ops().contains(&"container.signal".to_owned()));
    fake.let_go("container.stop");
}
