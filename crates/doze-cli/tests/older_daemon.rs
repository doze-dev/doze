//! `doze down` of a daemon that an older doze started: the first stop after an update. It does not say that it stops, reads
//! no file, and takes a second signal for a hurry that kills what has not stopped 2 s later.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
// Its daemon is a script, so what asks for a real one's socket is not used.
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use doze_projects::StackKey;
use std::io::Write as _;
use std::os::unix::process::CommandExt as _;
use std::process::Command;

/// Asked once it saves for some seconds and ends; asked twice it is cut short.
const DAEMON: &str = r#"
asked=0
trap 'asked=$((asked+1))' TERM
touch up
left=60
while :; do
  sleep 0.1
  [ $asked -ge 2 ] && { touch cut; exit 0; }
  [ $asked -eq 1 ] && left=$((left-1))
  [ $left -le 0 ] && { touch saved; exit 0; }
done
"#;

struct Old {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
    key: StackKey,
    pid: u32,
}

/// Its daemon runs, and holds the stack's daemon lock for as long as it does.
fn old() -> Old {
    let (sb, host, _) = setup::prepare(&["project bare".to_owned()]);
    let hcl = "stack = \"shop\"\napp \"db\" {\n  run = \"true\"\n}\n";
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    std::fs::create_dir_all(key.run_dir()).unwrap();
    let mut daemon = Command::new("/bin/sh")
        .args(["-c", DAEMON])
        .current_dir(&sb.root)
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = daemon.id();
    let mut lock = std::fs::File::create(key.run_dir().join("doze.daemon.lock")).unwrap();
    lock.lock().unwrap();
    write!(lock, "{pid} {}", doze_os::identity::mark(pid).unwrap()).unwrap();
    std::fs::write(key.pid_file(), format!("{pid}\n")).unwrap();
    std::thread::spawn(move || {
        let _ = daemon.wait();
        // As when a program that it was just starting has a copy of the lock until that runs.
        std::thread::sleep(std::time::Duration::from_millis(500));
        drop(lock);
    });
    while !sb.root.join("up").exists() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Old { sb, host, key, pid }
}

impl Old {
    fn down(&self, more: &[&str]) -> fixture::Ran {
        let args = [&["down"], more].concat();
        let ran = fixture::run(&self.sb, &self.host, Terminals::default(), false, &args);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        ran
    }

    fn was(&self, what: &str) -> bool {
        self.sb.root.join(what).exists()
    }
}

/// The first one was given up with Ctrl-C, or the app asked.
#[test]
fn a_second_down_waits_and_cuts_nothing_short() {
    let o = old();
    doze_daemon::stopping::ask(o.key.dir(), o.pid).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let down = o.down(&[]);
    assert!(o.was("saved") && !o.was("cut"), "{}", down.stderr);
    assert!(
        down.stderr
            .contains("doze is stopping already; waiting for what it runs"),
        "{}",
        down.stderr
    );
}

#[test]
fn one_down_asks_it_once() {
    let o = old();
    o.down(&[]);
    assert!(o.was("saved") && !o.was("cut"));
}

#[test]
fn now_cuts_it_short_whether_it_was_asked_before_or_not() {
    for asked in [true, false] {
        let o = old();
        if asked {
            doze_daemon::stopping::ask(o.key.dir(), o.pid).unwrap();
        }
        o.down(&["--now"]);
        assert!(o.was("cut") && !o.was("saved"), "asked before: {asked}");
    }
}
