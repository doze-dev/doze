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

/// More than the daemon's four blocking threads.
const CONTAINERS: usize = 7;
/// What has nothing to do with containers answers within this, on a machine with much to do.
const AT_ONCE: Duration = Duration::from_secs(4);
/// `up` asks the engine first whether a container would lose its data, for three seconds.
const ASKS_OF_DATA: Duration = Duration::from_secs(4);
/// What needs one says why it is not there within this: the hello's ten seconds, and the machine's own time.
const SAYS_WITHIN: Duration = Duration::from_secs(18);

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
            let port = doze_engine::ports::free_port().unwrap();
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
    let up = waiting.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&up.stderr).into_owned();
    assert!(!up.status.success() && text.contains(&said), "{text}");
    assert!(from.elapsed() < SAYS_WITHIN, "{:?}: {text}", from.elapsed());
    let (down, within) = down;
    let (code, text, took) = w.doze(down);
    assert_eq!(code, Some(0), "{text}");
    assert!(took < within, "{took:?}: {text}");
}

#[test]
fn one_that_greets_nobody_takes_down_nothing_else() {
    one_that_hangs_from("hello", (&["down"], SAYS_WITHIN));
}

#[test]
fn one_that_greets_and_says_no_more_takes_down_nothing_else() {
    // Told to stop now, it does not wait for the engine to be given up either.
    let now = (&["down", "--now"][..], Duration::from_secs(9));
    one_that_hangs_from("container.inspect", now);
}
