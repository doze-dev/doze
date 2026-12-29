//! `doze __daemon` started the way `up` starts it (doze-daemon's `ctl`): detached, its socket answering control
//! protocol 2, its pid file in Go's layout, a wake that runs an app of the stack, the stack lock held by one at a
//! time, and a stop that leaves no process, socket or pid file behind.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)] // test code

#[path = "support/ended.rs"]
mod ended;
#[path = "support/program.rs"]
mod program;

use doze_daemon::ctl::{self, RunDir, StackLock, Start};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ask(sock: &Path, line: &str) -> String {
    let w = doze_os::local::LocalStream::connect(sock).unwrap();
    w.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut r = BufReader::new(w.try_clone().unwrap());
    let mut w = w;
    w.write_all(b"{\"hello\":{\"proto\":2,\"client\":\"test\"}}\n")
        .unwrap();
    let mut hello = String::new();
    r.read_line(&mut hello).unwrap();
    w.write_all(format!("{line}\n").as_bytes()).unwrap();
    let mut answer = String::new();
    r.read_line(&mut answer).unwrap();
    answer
}

#[test]
fn up_starts_the_daemon_and_down_stops_it() {
    // The app's run line goes through `sh -c`, as Go's did; Windows runs commands its own way (W).
    if !Path::new("/bin/sh").exists() {
        return;
    }
    let root = Temp(std::env::temp_dir().join(format!("doze-cli-daemon-{}", std::process::id())));
    let (project, data) = (root.0.join("shop"), root.0.join("data"));
    std::fs::create_dir_all(&project).unwrap();
    let marker = root.0.join("web.ran");
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\ndata_dir = \"{}\"\n\napp \"web\" {{\n  run = \"echo up > {} && exec sleep 600\"\n}}\n",
        root.0.join("home").display(),
        data.display(),
        marker.display()
    );
    std::fs::write(project.join("doze.hcl"), hcl).unwrap();
    let run = RunDir::of(&data);
    let lock = StackLock::take(&run).unwrap();
    assert!(
        StackLock::try_take(&run).unwrap().is_none(),
        "one holder at a time"
    );
    let exe = program::wrapped(&root.0, &root.0.join("home"));
    let config = project.join("doze.hcl");
    let pid = ctl::start(
        &run,
        &Start {
            exe: &exe,
            config: &config,
            vars: &[],
            asleep: false,
            in_its_place: false,
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    drop(lock);
    assert!(ctl::running(&run));
    let line = std::fs::read_to_string(run.pid_file()).unwrap();
    assert_eq!(
        line,
        format!("{pid}\n"),
        "Go's pid file: the pid on line one"
    );
    assert_eq!(ctl::pid(&run), Some(pid));

    let status = ask(&run.socket(), r#"{"id":1,"op":"status"}"#);
    assert!(
        status.contains("\"ok\":true") && status.contains("\"web\""),
        "{status}"
    );
    let woke = ask(&run.socket(), r#"{"id":2,"op":"wake","db":"web"}"#);
    assert!(woke.contains("\"ok\":true"), "{woke}");
    let t = Instant::now();
    while !marker.exists() && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(marker.exists(), "the app ran");
    nothing_is_added_or_removed(&run);
    a_second_daemon_refuses_before_any_module_starts(&exe, &config);

    let _held = StackLock::take(&run).unwrap();
    assert_eq!(ended::stop(&run), Ok(true));
    assert!(!doze_os::process::alive(pid), "the daemon is gone");
    assert!(
        !run.socket().exists() && !run.pid_file().exists(),
        "it took its socket and pid file"
    );
    assert_eq!(ended::stop(&run), Ok(false), "nothing left to stop");
    assert!(
        ctl::tail_log(&run, 5).contains("serving shop"),
        "{}",
        ctl::tail_log(&run, 5)
    );
}

/// What runs is what doze.hcl says: an `add` (an older doze knew one) is refused, and only a shared container is removed.
fn nothing_is_added_or_removed(run: &RunDir) {
    let add = r#"{"id":3,"op":"add","block":"app \"late\" {\n  run = \"true\"\n}\n"}"#;
    let refused = ask(&run.socket(), add);
    assert!(refused.contains("unknown op: add"), "{refused}");
    let refused = ask(&run.socket(), r#"{"id":4,"op":"remove","db":"web"}"#);
    assert!(refused.contains("this daemon shares nothing"), "{refused}");
    let status = ask(&run.socket(), r#"{"id":5,"op":"status"}"#);
    assert!(
        status.contains("\"web\"") && !status.contains("\"late\""),
        "{status}"
    );
}

/// A second `__daemon` for a stack already served refuses before its catalog looks for a single module: the config
/// now names a module no registry has, and the refusal is still about the daemon.
fn a_second_daemon_refuses_before_any_module_starts(exe: &Path, config: &Path) {
    let before = std::fs::read_to_string(config).unwrap();
    std::fs::write(config, format!("{before}\nmodule nosuch \"x\" {{\n}}\n")).unwrap();
    let out = std::process::Command::new(exe)
        .args(["__daemon", "--config"])
        .arg(config)
        .env("DOZE_REGISTRY", "file:///nonexistent/doze-test-registry")
        .output()
        .unwrap();
    std::fs::write(config, before).unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && said.contains("a daemon already serves"),
        "{said}"
    );
}
