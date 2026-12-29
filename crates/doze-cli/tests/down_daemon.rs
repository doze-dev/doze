//! `doze down` with the real daemon: every service gets to finish what it does on its way out, what others need is
//! stopped after them, and a service that had to be killed is said to have been (the 2026-11-28 market `down`).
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

use doze_cli::Terminals;

/// Stops the daemon if a test failed before its `down`.
struct Reap(Option<u32>);

impl Drop for Reap {
    fn drop(&mut self) {
        if let Some(pid) = self.0.filter(|p| doze_os::process::alive(*p)) {
            let _ = doze_os::process::terminate(pid);
        }
    }
}

/// `down` lets each service finish what it does on its way out, and stops what others need last. `worker` needs
/// `broker` (`after`); on SIGTERM it takes 1.5 s, then notes whether `broker` is still up (its file is there) and only
/// then exits. The 2026-11-28 market `down` stopped a consumer together with its broker: the consumer waited on its
/// goodbye to the broker for its whole grace and was killed.
#[test]
fn down_waits_for_a_slow_stop_and_stops_dependants_first() {
    if !std::path::Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let up_file = sb.root.join("broker.up");
    let seen = sb.root.join("worker.seen");
    let (up_file, seen) = (up_file.display(), seen.display());
    let hcl = format!(
        r#"stack = "shop"
home = "{home}"

app "broker" {{
  run = "trap 'rm -f {up_file}; exit 0' TERM; touch {up_file}; while :; do sleep 0.1; done"
}}

app "worker" {{
  after = [app.broker]
  run   = "trap 'sleep 1.5; if [ -e {up_file} ]; then echo broker-up > {seen}; else echo broker-gone > {seen}; fi; exit 0' TERM; while :; do sleep 0.1; done"
}}
"#,
        home = sb.home().display(),
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let pid = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let _reap = Reap(pid);
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    assert!(up.stdout.contains("✓ worker awake"), "{}", up.stdout);
    let began = std::time::Instant::now();
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["--json", "down"]);
    let took = began.elapsed();
    assert_eq!(down.code, 0, "{}", down.stderr);
    let said = std::fs::read_to_string(sb.root.join("worker.seen")).unwrap_or_default();
    assert_eq!(
        said.trim(),
        "broker-up",
        "the worker finished its stop, with what it needs still up"
    );
    assert!(
        !sb.root.join("broker.up").exists(),
        "the broker was stopped after, by SIGTERM"
    );
    assert!(
        took >= std::time::Duration::from_millis(1500) && took < std::time::Duration::from_secs(60),
        "down waited for the slow stop: {took:?}"
    );
    let log = std::fs::read_to_string(key.log_file()).unwrap_or_default();
    assert!(!log.contains("SIGKILL"), "{log}");
}

/// A service that will not stop is killed after its grace, and that is said: a warning naming it in the daemon's log
/// and the journal's sleep says it was killed. The market valkey killed this way on 2026-11-28 lost its snapshot, and
/// nothing anywhere said it had been killed.
#[test]
fn a_kill_at_the_end_of_the_grace_is_said() {
    if !std::path::Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"stubborn\" {{\n  run = \"trap '' TERM; while :; do sleep 0.1; done\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let pid = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let _reap = Reap(pid);
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["--json", "down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    let log = std::fs::read_to_string(key.log_file()).unwrap_or_default();
    assert!(
        log.lines().any(
            |l| l.contains(" warning: \"stubborn\" did not exit within ")
                && l.ends_with("s of being asked to stop; it was killed (SIGKILL)")
        ),
        "{log}"
    );
    let journal = std::fs::read_to_string(key.run_dir().join("journal.jsonl")).unwrap_or_default();
    let sleep = journal
        .lines()
        .find(|l| l.contains("\"kind\":\"sleep\"") && l.contains("\"stubborn\""))
        .unwrap_or_default();
    assert!(
        sleep.contains("killed: \\\"stubborn\\\" did not exit within "),
        "{journal}"
    );
}

/// A stack of one app, awake; its daemon's pid.
struct One {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
    key: doze_projects::StackKey,
    pid: u32,
    _reap: Reap,
}

impl One {
    fn up(app: &str) -> Option<One> {
        if !std::path::Path::new("/bin/sh").exists() || !setup::sockets() {
            return None;
        }
        let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
        host.daemon_exe = Some(sb.program());
        let app = app.replace("ROOT", &sb.root.display().to_string());
        let home = sb.home();
        let hcl = format!("stack = \"shop\"\nhome = \"{}\"\n\n{app}", home.display());
        std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
        let key = doze_projects::StackKey::for_config(&home, &sb.project().join("doze.hcl"));
        let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
        assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
        let pid = doze_projects::daemon_pid(&key).unwrap().pid;
        let one = One {
            sb,
            host,
            key,
            pid,
            _reap: Reap(Some(pid)),
        };
        // The app has set what it does when it is asked to stop.
        one.wait_for(&|| one.sb.root.join("up").exists());
        Some(one)
    }

    fn run(&self, args: &[&str]) -> fixture::Ran {
        fixture::run(&self.sb, &self.host, Terminals::default(), false, args)
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.key.log_file()).unwrap_or_default()
    }

    fn wait_for(&self, what: &dyn Fn() -> bool) {
        let began = std::time::Instant::now();
        while !what() {
            assert!(
                began.elapsed() < std::time::Duration::from_secs(60),
                "{}",
                self.log()
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    /// Asked to stop by a signal, and heard.
    fn asked(&self) {
        doze_os::process::terminate(self.pid).unwrap();
        self.wait_for(&|| self.log().contains("doze daemon: stopping (asked to)"));
    }
}

const SAVES: &str = r#"app "db" {
  run          = "trap 'sleep 5; touch ROOT/saved; exit 0' TERM; touch ROOT/up; while :; do sleep 0.1; done"
  stop_timeout = "1m"
}
"#;

const STUBBORN: &str = r#"app "db" {
  run          = "trap '' TERM; touch ROOT/up; while :; do sleep 0.1; done"
  stop_timeout = "2m"
}
"#;

/// A second `doze down` (after a Ctrl-C, or because the first seemed to hang) cut a database's time to stop to 2 s, and
/// killed it. It waits as the first did, and says for what.
#[test]
fn a_second_stop_request_changes_nothing() {
    let Some(one) = One::up(SAVES) else { return };
    one.asked();
    doze_os::process::terminate(one.pid).unwrap();
    let down = one.run(&["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert!(
        one.sb.root.join("saved").exists(),
        "it was killed: {}",
        one.log()
    );
    assert!(
        down.stderr.contains("doze is stopping already") && down.stderr.contains("db"),
        "{}",
        down.stderr
    );
    assert!(down.stdout.contains("doze stopped"), "{}", down.stdout);
    assert!(!doze_os::process::alive(one.pid));
    assert!(!one.log().contains("SIGKILL"), "{}", one.log());
    let run = one.key.run_dir();
    assert!(!run.join("doze.stopping").exists() && !run.join("doze.stop-now").exists());
}

/// Only who says so cuts it short, and hears what that costs.
#[test]
fn down_now_cuts_short_what_is_stopping() {
    let Some(one) = One::up(STUBBORN) else { return };
    one.asked();
    let began = std::time::Instant::now();
    let down = one.run(&["down", "--now"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert!(began.elapsed() < std::time::Duration::from_secs(60));
    assert!(
        down.stderr.contains("db") && down.stderr.contains("may be lost"),
        "{}",
        down.stderr
    );
    let log = one.log();
    assert!(
        log.contains("\"db\" was killed (SIGKILL): told to stop now"),
        "{log}"
    );
}

#[test]
fn down_now_stops_one_that_runs_in_a_hurry_too() {
    let Some(one) = One::up(STUBBORN) else { return };
    let plan = one.run(&["down", "--now", "--dry-run"]);
    assert!(plan.stdout.contains("may be lost"), "{}", plan.stdout);
    let began = std::time::Instant::now();
    let down = one.run(&["down", "--now"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert!(began.elapsed() < std::time::Duration::from_secs(60));
    assert!(down.stderr.contains("may be lost"), "{}", down.stderr);
    assert!(one.log().contains("told to stop now"), "{}", one.log());
}

/// #186: `doze down -c <dir>`, run from another folder, stops the stack `doze up` started from inside `<dir>`, whether
/// `-c` names the folder or its doze.hcl, and however the folder is spelled (here through a symlink, as `/tmp` is
/// `/private/tmp` on a Mac). `-c <dir>` used to hash the folder's parent, and a symlinked spelling hashed the link.
#[test]
fn down_with_c_from_elsewhere_stops_the_stack_up_started_inside() {
    if !std::path::Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"while :; do sleep 0.1; done\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let link = sb.root.join("link");
    std::os::unix::fs::symlink(sb.project(), &link).unwrap();
    let elsewhere = sb.registry();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let real = sb.project().display().to_string();
    let linked = link.display().to_string();
    for c in [
        real.clone(),
        format!("{real}/doze.hcl"),
        linked.clone(),
        format!("{linked}/doze.hcl"),
    ] {
        let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
        let pid = doze_projects::daemon_pid(&key).map(|p| p.pid);
        let _reap = Reap(pid);
        assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
        let pid = pid.expect("up left a daemon pid");
        let down = fixture::run_in(
            &sb,
            &host,
            Terminals::default(),
            false,
            &elsewhere,
            &["--json", "-c", &c, "down"],
        );
        assert_eq!(down.code, 0, "-c {c}: {}\n{}", down.stdout, down.stderr);
        assert!(
            down.stdout.contains("\"stopped\": true") || down.stdout.contains("\"stopped\":true"),
            "-c {c}: {}",
            down.stdout
        );
        assert!(
            !doze_os::process::alive(pid),
            "-c {c}: daemon {pid} still running"
        );
        // The app finds the stack by the folder of the doze.hcl in its record.
        let record = doze_projects::load(key.dir()).unwrap().unwrap();
        let file = std::path::PathBuf::from(&record.config);
        assert_eq!(file.file_name().unwrap(), "doze.hcl", "-c {c}");
        let folder = file.parent().unwrap().canonicalize().unwrap();
        assert_eq!(folder, sb.project().canonicalize().unwrap(), "-c {c}");
    }
}
