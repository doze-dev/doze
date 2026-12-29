//! A stack container's end against the scripted engine: put to sleep when its process is stopped (stopped instead by
//! an engine that cannot), and stopped at the daemon's end only while it sleeps. Each is a table over what the engine
//! says, and each is asked twice: the second time changes nothing.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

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

/// What the engine refuses to stop at the daemon's end is written down for the next `up` or `down`, and what it stopped is
/// not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_does_not_stop_is_handed_over() {
    use super::truth_run_tests::{Scratch, always, two};
    let s = Scratch::new("hand-over");
    let (fake, all) = two(&s);
    let frame = |line: &str| serde_json::from_str::<serde_json::Value>(line).unwrap();
    let refuses = [frame(&err("internal", "the VM is busy"))];
    fake.answer(&always("container.stop", NAME, &refuses))
        .unwrap();
    let stops = [frame(&view("exited"))];
    fake.answer(&always("container.stop", "post-push", &stops))
        .unwrap();
    let run = s.0.join("data/run");
    std::fs::create_dir_all(&run).unwrap();
    // Those of a module instance that nobody stops here.
    let up = super::StillUp::of(&all, vec!["kube/dev.post".to_owned()]);
    let stop = super::stop_all_left(&all, &up);
    up.handed_over(&run, fake.socket(), stop).await;
    let left = crate::not_stopped::names(&run);
    assert_eq!(left, [NAME, "the containers of kube/dev.post"]);
}
