//! A start that hangs in something of its own: `up`, `status` and `why` say in what, by its command or its file, and since
//! when; what has nothing to do with it goes on; and it can be ended.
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

use doze_projects::StackKey;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const HCL: &str = r#"stack = "shop"

app "web" {
  run = "exec sleep 600"
}

app "slow" {
  run      = "exec sleep 600"
  on_ready = ["sleep 601"]
}

app "early" {
  run   = "exec sleep 600"
  setup = ["sleep 602"]
}

app "piped" {
  run      = "exec sleep 600"
  env_file = "env.pipe"
}

container "boxed" {
  image    = "nginx:1"
  env_file = "env.pipe"
}

task "tasked" {
  run      = "test \"$TOKEN\" = whole"
  env_file = "task.pipe"
}
"#;

struct World(fixture::Sandbox);

impl Drop for World {
    fn drop(&mut self) {
        let key = StackKey::for_config(&self.0.home(), &self.0.project().join("doze.hcl"));
        if doze_projects::daemon_pid(&key).is_some_and(|p| p.alive) {
            let _ = self.command(&["down", "--now"]).output();
        }
    }
}

impl World {
    fn new() -> World {
        let sb = setup::prepare(&["project bare".to_owned()]).0;
        std::fs::write(sb.project().join("doze.hcl"), HCL).unwrap();
        for pipe in ["env.pipe", "task.pipe"] {
            let made = Command::new("mkfifo").arg(sb.project().join(pipe)).status();
            assert!(made.unwrap().success());
        }
        World(sb)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = fixture::program::doze(&self.0.home());
        c.args(args)
            .current_dir(self.0.project())
            .env("DOZE_ZONE", "off")
            .env("DOZE_NO_UPDATE_NOTIFIER", "1")
            .stdin(Stdio::null())
            .env_remove("CI");
        c
    }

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

    /// What `why` says of `name`, once it has `words` in it.
    fn why(&self, name: &str, words: &str) -> String {
        let from = Instant::now();
        loop {
            let (_, text, _) = self.doze(&["why", name]);
            if text.contains(words) {
                return text;
            }
            assert!(from.elapsed() < Duration::from_secs(15), "{text}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// A daemon that opened it as it reads doze.hcl would start nothing, and could not be stopped.
fn a_pipe_of_a_container_is_refused_and_not_opened(w: &World) {
    // A container's is read when doze.hcl is, so a pipe is refused, and holds up neither that nor the others.
    let (code, text, took) = w.doze(&["wake", "boxed"]);
    assert!(
        code != Some(0) && took < Duration::from_secs(8),
        "{took:?}: {text}"
    );
    let why = "env.pipe cannot be read: it is not a regular file";
    assert!(text.contains(why), "{text}");
    // Lint does not call a pipe that is there missing.
    let (_, lint, _) = w.doze(&["lint"]);
    assert!(!lint.contains("does not exist"), "{lint}");
    assert!(lint.contains("is not a regular file"), "{lint}");
    // Down at once, and up again.
    for args in [&["down"][..], &["up", "web"]] {
        let (code, text, took) = w.doze(args);
        assert!(
            code == Some(0) && took < Duration::from_secs(8),
            "{args:?} {took:?}: {text}"
        );
    }
}

/// As a person who has to allow it does.
fn a_pipe_whose_writer_comes_late(w: &World) {
    let task = w.begin(&["task", "tasked"]);
    std::thread::sleep(Duration::from_millis(500));
    std::fs::write(w.0.project().join("task.pipe"), "TOKEN=whole\n").unwrap();
    let out = task.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_start_that_hangs_says_in_what_and_holds_up_nobody() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    let waits = [
        ("slow", "running on_ready: sleep 601"),
        ("early", "running setup: sleep 602"),
        ("piped", "env.pipe, which is a named pipe"),
    ];
    let (code, text, took) = w.doze(&["up", "web"]);
    assert!(
        code == Some(0) && took < Duration::from_secs(8),
        "{took:?}: {text}"
    );
    a_pipe_of_a_container_is_refused_and_not_opened(&w);
    let ups: Vec<Child> = waits
        .iter()
        .map(|(name, _)| w.begin(&["up", name]))
        .collect();
    for (name, words) in waits {
        let text = w.why(name, words);
        assert!(text.contains("waking"), "{name}: {text}");
    }
    // Looking wakes nothing, and takes nothing out of the pipe.
    let (code, status, took) = w.doze(&["status"]);
    assert!(
        code == Some(0) && took < Duration::from_secs(4),
        "{took:?}: {status}"
    );
    for (_, words) in waits {
        assert!(
            status.contains(words.split(',').next().unwrap()),
            "{words}: {status}"
        );
    }
    // `up` says it, and Ctrl-C ends the wait.
    std::thread::sleep(Duration::from_millis(1500));
    for (up, (name, words)) in ups.into_iter().zip(waits) {
        let ended = Command::new("kill")
            .args(["-INT", &up.id().to_string()])
            .status();
        assert!(ended.unwrap().success());
        let out = up.wait_with_output().unwrap();
        let text = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            out.status.code() == Some(130) && text.contains(words),
            "{name}: {text}"
        );
    }
    // A command that hangs is no download: `--timeout` holds.
    let (code, text, took) = w.doze(&["wake", "slow", "--timeout", "6s"]);
    assert!(
        code != Some(0) && text.contains(waits[0].1) && took < Duration::from_secs(10),
        "{took:?}: {text}"
    );
    a_pipe_whose_writer_comes_late(&w);
    let (code, text, took) = w.doze(&["down"]);
    assert!(
        code == Some(0) && took < Duration::from_secs(12),
        "{took:?}: {text}"
    );
}
