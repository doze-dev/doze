//! A containers engine that hangs: it takes every connection and says nothing, or greets and says nothing after that. Real
//! daemons, and a stack with an app, a task and more containers than the daemon has threads that serve commands. What is no
//! container goes on as ever, what is one says who does not answer, and `down` ends.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/setup.rs"]
mod setup;

use doze_containers_client::fake::FakeEngine;
use doze_projects::StackKey;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// What the engine says of each container once it answers.
const NONE_THERE: &str = r#"{"on": "container.inspect", "repeat": true, "frames": [{"err": {"code": "not-found", "message": "no such container"}}]}"#;
/// More than the daemon's four blocking threads.
const CONTAINERS: usize = 7;
/// What has nothing to do with containers answers within this, on a machine with much to do.
const AT_ONCE: Duration = Duration::from_secs(4);
/// `status` asks the engine whether it answers, for as long as makes it silent.
const ASKS_ENGINE: Duration = doze_containers_client::patience::HELLO_WITHIN;
/// `up` asks the engine first whether a container would lose its data, for three seconds.
const ASKS_OF_DATA: Duration = Duration::from_secs(4);
/// What needs one says why it is not there within this: that question, a look of three seconds before the start and one
/// after it, the start's own ten seconds, and the machine's time.
const SAYS_WITHIN: Duration = Duration::from_secs(26);

struct World {
    sb: fixture::Sandbox,
    engine: FakeEngine,
}

impl Drop for World {
    fn drop(&mut self) {
        let key = StackKey::for_config(&self.sb.home(), &self.sb.project().join("doze.hcl"));
        if let Some(p) = doze_projects::daemon_pid(&key).filter(|p| p.alive) {
            let _ = doze_os::process::kill(p.pid);
        }
    }
}

impl World {
    fn new() -> World {
        let sb = setup::prepare(&["project bare".to_owned()]).0;
        let run = sb.home().join("containers/run");
        let hello = "{\"hello\": {\"proto\": 1, \"version\": \"0.1.10\"}}\n";
        let engine = FakeEngine::start(&run, hello).unwrap();
        let mut hcl = "stack = \"shop\"\n\napp \"web\" {\n  run = \"exec sleep 600\"\n}\n\ntask \"hi\" {\n  run = \"true\"\n}\n".to_owned();
        for n in 0..CONTAINERS {
            let port = doze_module_test::sandbox::free_port().unwrap();
            hcl +=
                &format!("\ncontainer \"c{n}\" {{\n  image = \"nginx:1\"\n  port  = {port}\n}}\n");
        }
        std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
        World { sb, engine }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = fixture::program::doze(&self.sb.home());
        c.args(args)
            .current_dir(self.sb.project())
            .env("DOZE_CONTAINERS_RUN", self.sb.home().join("containers/run"))
            .env("DOZE_ZONE", "off")
            .env("DOZE_NO_UPDATE_NOTIFIER", "1")
            .stdin(Stdio::null())
            .env_remove("CI");
        c
    }

    /// Its code, what it said, and how long it took.
    fn doze(&self, args: &[&str]) -> (Option<i32>, String, Duration) {
        let from = Instant::now();
        let out = self.command(args).output().unwrap();
        let text = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
        (out.status.code(), text, from.elapsed())
    }

    fn begin(&self, args: &[&str]) -> Child {
        let mut c = self.command(args);
        c.stdout(Stdio::null()).stderr(Stdio::piped());
        c.spawn().unwrap()
    }

    fn at_once(&self, args: &[&str]) {
        let (code, text, took) = self.doze(args);
        assert_eq!(code, Some(0), "{args:?}: {text}");
        let limit = match args {
            ["up", ..] => AT_ONCE + ASKS_OF_DATA,
            ["status"] => AT_ONCE + ASKS_ENGINE,
            _ => AT_ONCE,
        };
        assert!(took < limit, "{args:?} took {took:?}: {text}");
    }
}

fn one_that_hangs_from(op: &str, down: (&[&str], Duration)) {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    w.engine.hold(op);
    w.at_once(&["up", "web"]);
    // A wait for each container, all of them at once.
    let names: Vec<String> = (0..CONTAINERS).map(|n| format!("c{n}")).collect();
    let all = ["up"].into_iter().chain(names.iter().map(String::as_str));
    let from = Instant::now();
    let waiting = w.begin(&all.collect::<Vec<_>>());
    let waiting = std::thread::spawn(move || (waiting.wait_with_output().unwrap(), from.elapsed()));
    std::thread::sleep(Duration::from_millis(700));
    for args in [&["status"][..], &["task", "hi"], &["sleep", "web"]] {
        w.at_once(args);
    }
    let said = format!(
        "the containers engine runs (pid {}) but does not answer",
        std::process::id()
    );
    // This engine is the test's own process, on every system one that no service starts again.
    let way = format!("kill -9 {} ends it", std::process::id());
    if op == "hello" {
        for args in [&["status"][..], &["why", "c0"]] {
            let (_, text, _) = w.doze(args);
            assert!(text.contains(&said) && text.contains(&way), "{text}");
        }
    }
    let (up, took) = waiting.join().unwrap();
    let text = String::from_utf8_lossy(&up.stderr).into_owned();
    assert!(!up.status.success() && text.contains(&said), "{text}");
    assert!(took < SAYS_WITHIN, "{took:?}: {text}");
    let (down, within) = down;
    let (code, text, took) = w.doze(down);
    assert!(took < within, "{took:?}: {text}");
    // Nobody saw a container stop: that is no success, and they are named.
    assert_eq!(code, Some(1), "{text}");
    for says in ["may run on", "shop-c0", "is not known", "does not answer"] {
        assert!(text.contains(says), "{says}: {text}");
    }
    assert!(!text.contains("doze stopped"), "{text}");
    if down.contains(&"--json") {
        let said: serde_json::Value =
            serde_json::from_str(&text[text.find("{\n").unwrap()..]).unwrap();
        let blocks = said["error"]["blocks"].as_array().unwrap();
        let state = |name| blocks.iter().find(|b| b["name"] == name).unwrap()["state"].clone();
        assert_eq!(
            (state("c0"), state("web")),
            ("not known".into(), "stopped".into())
        );
    }
    // Once it answers again the next one knows, and there is nothing left to do.
    w.engine.answer(NONE_THERE).unwrap();
    w.engine.let_go(op);
    let (code, text, _) = w.doze(&["down"]);
    assert_eq!(code, Some(0), "{text}");
}

/// A project that never ran has nothing to ask of the engine, and `down` of one that is down says no daemon ended.
#[test]
fn a_down_with_no_daemon_does_not_say_that_one_ended() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    w.engine.hold("container.inspect");
    let (code, text, took) = w.doze(&["down"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("doze is not running") && took < AT_ONCE,
        "{took:?}: {text}"
    );
    w.engine.let_go("container.inspect");
    w.engine.answer(NONE_THERE).unwrap();
    w.at_once(&["up", "web"]);
    w.at_once(&["down"]);
    w.engine.hold("container.inspect");
    let (code, text, _) = w.doze(&["down", "--now"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("doze is not running, but its containers may"),
        "{text}"
    );
    assert!(!text.contains("has ended"), "{text}");
}

/// A container whose block changed, which `up` could not make again: it is there with all it wrote.
#[test]
fn what_was_not_made_again_is_not_said_to_be_deleted() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    let old = r#"{"on": "container.inspect", "repeat": true, "frames": [{"ok": {"container": {"id": "c0c0", "name": "shop-c0", "image": "nginx:1", "image_digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": "exited", "created_ms": 1, "started_ms": 2, "request": {"labels": {"dev.doze.stack": "shop", "dev.doze.block": "c0", "dev.doze.spec": "older"}}, "sleep": {"rule": "never"}}}}]}"#;
    let none = r#"{"on": "volume.list", "repeat": true, "frames": [{"ok": {"volumes": []}}]}"#;
    w.engine.answer(none).unwrap();
    w.engine.answer(old).unwrap();
    let (_, plan, _) = w.doze(&["up", "c0", "--dry-run"]);
    let then = "is made again when it next starts";
    assert!(plan.contains(then), "{plan}");
    let (code, text, _) = w.doze(&["up", "c0"]);
    assert_ne!(code, Some(0), "{text}");
    assert!(
        text.contains(then) && !text.contains("was made again"),
        "{text}"
    );
    w.doze(&["down"]);
}

#[test]
fn one_that_greets_nobody_takes_down_nothing_else() {
    let both = SAYS_WITHIN + Duration::from_secs(5);
    one_that_hangs_from("hello", (&["down"], both));
}

#[test]
fn one_that_greets_and_says_no_more_takes_down_nothing_else() {
    // Told to stop now, it does not wait for the engine to be given up either: 3 s for its stops, 5 s for a last look.
    let now = (&["--json", "down", "--now"][..], Duration::from_secs(14));
    one_that_hangs_from("container.inspect", now);
}
