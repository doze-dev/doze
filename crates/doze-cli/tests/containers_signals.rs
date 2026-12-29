//! What a real `run` hears from outside, through both front doors: the built `doze containers run`, and `dzc run` as its
//! program is (`doze_containers_cli::process` and nothing else), which this test is itself when it is started as one. Each
//! is sent a signal while its program runs in the scripted engine, and must pass on that very signal. A program that takes
//! over Ctrl-C alone calls SIGTERM a Ctrl-C, and is ended by the end of its terminal before it can say so.
#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stdout)]

use std::process::ExitCode;

/// Set for this program when it is to be `dzc`.
const AS_DZC: &str = "DOZE_TEST_AS_DZC";

fn main() -> ExitCode {
    if std::env::var_os(AS_DZC).is_some() {
        let inv = doze_containers_cli::Invocation::dzc();
        return ExitCode::from(doze_containers_cli::process(&inv, "0.1.0"));
    }
    // `cargo test` passes its own flags (`--nocapture`, a filter): this is the one test, run whatever they say.
    #[cfg(unix)]
    for door in [doors::doze, doors::dzc] {
        for (signal, times, exit) in [("TERM", 2, 130), ("HUP", 1, 129)] {
            doors::passes_on(door, signal, times, exit);
        }
        doors::goes_on_under_nohup(door);
    }
    println!(
        "containers_signals: doze and dzc pass on SIGTERM and SIGHUP, and what is ignored stays so"
    );
    ExitCode::SUCCESS
}

#[cfg(unix)]
#[path = "support/program.rs"]
mod program;

#[cfg(unix)]
mod doors {
    use super::{AS_DZC, program};
    use doze_containers_client::fake::FakeEngine;
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    pub(crate) fn doze(home: &Path) -> Command {
        let mut cmd = program::doze(home);
        cmd.arg("containers");
        cmd
    }

    pub(crate) fn dzc(home: &Path) -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.envs(program::own(home)).env(AS_DZC, "1");
        cmd
    }

    /// A folder with a short path, for the engine's socket.
    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A program that is still there when a test stops is ended.
    struct Run(Child);

    impl Drop for Run {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// The container `web`, whose program writes nothing and does not end.
    fn engine(run: &Path) -> FakeEngine {
        let web = json!({
            "id": "a".repeat(64), "name": "web", "image": "alpine", "phase": "running", "created_ms": 1,
            "image_digest": format!("sha256:{}", "b".repeat(64)), "request": {}, "sleep": {"rule": "default"},
        });
        let status =
            json!({"vm": "awake", "footprint_bytes": 0, "running": 1, "version": "0.1.11"});
        let mut script = vec![
            json!({"hello": {"proto": 1, "version": "0.1.11"}}),
            json!({"on": "docker", "when": {"path": "/events"}, "repeat": true, "frames": []}),
        ];
        for (op, ok) in [
            ("container.create", json!({"container": web})),
            ("container.start", json!({"container": web})),
            ("container.inspect", json!({"container": web})),
            // A ticket with no bytes in the script: the output stays open.
            ("container.attach", json!({"stream": "T9"})),
            ("container.signal", json!({"done": {}})),
            ("engine.status", json!({"engine": status})),
        ] {
            script.push(json!({"on": op, "repeat": true, "frames": [{"ok": ok}]}));
        }
        let lines: Vec<String> = script.iter().map(Value::to_string).collect();
        FakeEngine::start(run, &lines.join("\n")).unwrap()
    }

    /// The signals the engine was asked to pass on.
    fn passed_on(engine: &FakeEngine) -> Vec<String> {
        let all = engine.seen().into_iter();
        all.filter_map(|l| serde_json::from_str::<Value>(&l).ok())
            .filter(|r| r.get("op").is_some_and(|op| op == "container.signal"))
            .filter_map(|r| Some(r.get("signal")?.as_str()?.to_owned()))
            .collect()
    }

    fn until(what: &str, mut is: impl FnMut() -> bool) {
        let since = Instant::now();
        while !is() {
            assert!(since.elapsed() < Duration::from_secs(30), "never: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn send(run: &Run, signal: &str) {
        let pid = run.0.id().to_string();
        let sent = Command::new("/bin/kill")
            .args(["-s", signal, &pid])
            .status();
        assert!(sent.unwrap().success());
    }

    /// A `run` through `door` that ignores HUP and INT when it begins, as under `nohup` and by a script's `&`: they do
    /// nothing, and TERM is passed on as ever.
    pub(crate) fn goes_on_under_nohup(door: fn(&Path) -> Command) {
        let dir = Dir(PathBuf::from(format!("/tmp/dz-hup-{}", std::process::id())));
        let engine = engine(&dir.0.join("run"));
        let real = door(&dir.0.join("home"));
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "trap '' HUP INT; exec \"$0\" \"$@\""]);
        cmd.arg(real.get_program()).args(real.get_args());
        for (name, value) in real.get_envs() {
            match value {
                Some(value) => cmd.env(name, value),
                None => cmd.env_remove(name),
            };
        }
        cmd.args(["run", "alpine", "x"])
            .env("DOZE_CONTAINERS_RUN", dir.0.join("run"))
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        let mut run = Run(cmd.spawn().unwrap());
        until("it runs", || {
            engine.ops().contains(&"container.start".into())
        });
        std::thread::sleep(Duration::from_millis(500));
        for signal in ["HUP", "INT", "HUP"] {
            send(&run, signal);
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(run.0.try_wait().unwrap(), None, "{cmd:?}: SIG{signal}");
        }
        assert!(passed_on(&engine).is_empty(), "{cmd:?}");
        send(&run, "TERM");
        until("SIGTERM is passed on", || !passed_on(&engine).is_empty());
        assert_eq!(passed_on(&engine), ["SIGTERM"], "{cmd:?}");
    }

    /// `run` through `door` is sent `signal`, `times` over: its program is told once, by that name, and the run ends with
    /// `exit`.
    pub(crate) fn passes_on(door: fn(&Path) -> Command, signal: &str, times: usize, exit: i32) {
        let dir = Dir(PathBuf::from(format!("/tmp/dz-sig-{}", std::process::id())));
        let engine = engine(&dir.0.join("run"));
        let mut cmd = door(&dir.0.join("home"));
        cmd.args(["run", "alpine", "x"])
            .env("DOZE_CONTAINERS_RUN", dir.0.join("run"))
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        let named = format!("{cmd:?} and SIG{signal}");
        let mut run = Run(cmd.spawn().unwrap());
        until("it runs", || {
            engine.ops().contains(&"container.start".into())
        });
        // Its signals are taken over just after the start was answered.
        std::thread::sleep(Duration::from_millis(500));
        for _ in 0..times {
            send(&run, signal);
            let mut ended = None;
            until("the signal is passed on, or the run ended", || {
                ended = run.0.try_wait().unwrap();
                ended.is_some() || !passed_on(&engine).is_empty()
            });
            assert!(
                !passed_on(&engine).is_empty(),
                "{named}: {ended:?}, told nobody"
            );
        }
        let ended = run.0.wait().unwrap();
        assert_eq!(passed_on(&engine), [format!("SIG{signal}")], "{named}");
        assert_eq!(ended.code(), Some(exit), "{named}");
    }
}
