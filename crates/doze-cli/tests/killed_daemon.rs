//! A stack daemon that was killed outright (SIGKILL, a crash) leaves what it started running on macOS, where nothing
//! takes a process down with its parent. The next `doze up` and a `doze down` both stop those leftovers, asking each
//! to stop and waiting before any kill, so a data store still writes its data.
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
#[allow(dead_code)]
#[path = "support/two.rs"]
mod two;

use doze_cli::Terminals;
use std::path::Path;
use std::time::{Duration, Instant};

/// Stops the daemon and the app if a test failed before its `down`.
struct Reap(Vec<u32>);

impl Drop for Reap {
    fn drop(&mut self) {
        for pid in self.0.iter().filter(|p| doze_os::process::alive(**p)) {
            let _ = doze_os::process::kill(*pid);
        }
    }
}

/// A stack with one app, `cache`, which appends its pid to `pids` at each start and, asked to stop (SIGTERM, or
/// Linux's parent-death SIGINT), takes half a second and then appends a line to `saved`. Its stderr goes nowhere: a
/// `sleep` that is killed with the group makes the shell write "Terminated", and to the pipe a dead daemon leaves
/// behind that write ends the shell before it has saved. Its first `sleep` ignores the signals too, so the trap runs
/// at once.
fn stack(sb: &fixture::Sandbox) {
    stack_with(sb, "");
}

/// [`stack`], whose app first runs the shell line `first`.
fn stack_with(sb: &fixture::Sandbox, first: &str) {
    let (pids, saved) = (sb.root.join("cache.pids"), sb.root.join("cache.saved"));
    let hcl = format!(
        r#"stack = "shop"
home = "{home}"

app "cache" {{
  run = "exec 2>/dev/null; trap 'sleep 0.5; echo saved >> {saved}; exit 0' TERM INT; {first} echo $$ >> {pids}; while :; do (trap '' TERM INT; exec sleep 0.1); done"
}}
"#,
        home = sb.home().display(),
        saved = saved.display(),
        pids = pids.display(),
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
}

fn lines(file: &Path) -> Vec<String> {
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The pid the app wrote at its first start (`up` answers once it is spawned, a moment before the shell writes it).
fn first_start(pids: &Path) -> u32 {
    let from = Instant::now();
    loop {
        if let Some(pid) = lines(pids).first().and_then(|l| l.parse().ok()) {
            return pid;
        }
        assert!(
            from.elapsed() < Duration::from_secs(10),
            "the app never started"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// [`gone_within`], of the one process: what it started may stay.
fn ends_within(pid: u32, within: Duration) -> bool {
    waited(within, || !doze_os::process::alive(pid))
}

fn gone_within(pid: u32, within: Duration) -> bool {
    waited(within, || !doze_os::process::tree_alive(pid))
}

fn waited(within: Duration, over: impl Fn() -> bool) -> bool {
    let from = Instant::now();
    while !over() {
        if from.elapsed() > within {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// `up`, then the daemon killed outright; the daemon's pid and the app's. Where the system asks the app to end with its
/// daemon (Linux) that is over when this comes back: until then the app takes its half second, and is there to a look.
fn up_then_kill_the_daemon(sb: &fixture::Sandbox, host: &fixture::FakeHost) -> (Reap, u32) {
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let up = fixture::run(sb, host, Terminals::default(), false, &["up"]);
    let daemon = doze_projects::daemon_pid(&key).map(|p| p.pid).unwrap();
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    let app = first_start(&sb.root.join("cache.pids"));
    let reap = Reap(vec![daemon, app]);
    doze_os::process::kill(daemon).unwrap();
    assert!(gone_within(daemon, Duration::from_secs(10)));
    if doze_os::process::leader_dies_with_parent() {
        assert!(ends_within(app, Duration::from_secs(10)));
    }
    (reap, app)
}

/// After the daemon is killed, the next `up` stops the app the old daemon left before it starts a new one: one copy
/// runs, and the old one finished what it does on its way out.
#[test]
fn the_next_up_stops_what_a_killed_daemon_left_running() {
    if !Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    stack(&sb);
    let (mut reap, old) = up_then_kill_the_daemon(&sb, &host);
    let was_left = doze_os::process::tree_alive(old);
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));

    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    reap.0
        .extend(doze_projects::daemon_pid(&key).map(|p| p.pid));
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    if was_left {
        // What the start waits for, on a pipe too.
        let waits = format!("› stopping 1 process a stopped daemon left behind (pid {old})");
        assert!(up.stderr.contains(&waits), "{}", up.stderr);
    }
    assert!(
        !doze_os::process::tree_alive(old),
        "the app the killed daemon left is still running beside the new one"
    );
    assert_eq!(
        lines(&sb.root.join("cache.saved")).len(),
        1,
        "the leftover was not given the time to finish its stop"
    );
    let started = lines(&sb.root.join("cache.pids"));
    assert_eq!(started.len(), 2, "{started:?}");
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert!(gone_within(
        started[1].parse().unwrap(),
        Duration::from_secs(10)
    ));
}

/// After the daemon is killed, `down` stops the app it left and says so.
#[test]
fn down_stops_what_a_killed_daemon_left_running() {
    if !Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    stack(&sb);
    let (_reap, old) = up_then_kill_the_daemon(&sb, &host);
    let was_left = doze_os::process::tree_alive(old);
    let status = fixture::run(&sb, &host, Terminals::default(), false, &["status"]).stdout;
    let (state, note) = match was_left {
        true => ("running", format!("left running (pid {old})")),
        false => ("stopped", "doze up starts it".to_owned()),
    };
    assert!(status.contains(state) && status.contains(&note), "{status}");
    assert!(!status.contains("asleep"), "{status}");
    // Nobody can put that to sleep, and it is not said to be.
    for args in [&["sleep"][..], &["sleep", "cache"], &["sleep", "--dry-run"]] {
        let sleep = fixture::run(&sb, &host, Terminals::default(), false, args);
        assert_eq!(sleep.code, u8::from(was_left), "{args:?}: {}", sleep.stderr);
        let said = format!("{}{}", sleep.stdout, sleep.stderr);
        assert_eq!(said.contains("nothing is awake"), !was_left, "{said}");
        assert_eq!(said.contains("left cache running"), was_left, "{said}");
        assert_eq!(said.contains("doze down"), was_left, "{said}");
    }

    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert!(
        gone_within(old, Duration::from_secs(1)),
        "down left it running"
    );
    assert_eq!(lines(&sb.root.join("cache.saved")).len(), 1);
    let status = fixture::run(&sb, &host, Terminals::default(), false, &["status"]).stdout;
    assert!(status.contains("stopped"), "{status}");
    let sleep = fixture::run(&sb, &host, Terminals::default(), false, &["sleep"]);
    assert_eq!(sleep.code, 0, "{}", sleep.stderr);
    assert!(
        sleep.stdout.contains("nothing is awake"),
        "{}",
        sleep.stdout
    );
    if was_left {
        let said = format!("{}{}", down.stdout, down.stderr);
        assert!(
            said.contains("stopped 1 process that a doze daemon which was killed had left running"),
            "{said}"
        );
        assert!(
            down.stdout.contains("✓ stopped what doze had left running")
                && !down.stdout.contains("not running"),
            "{said}"
        );
    }
}

/// Whether a daemon stops or a `down` ends what a killed one left: an app ends before the one it needs, and a `status`
/// meanwhile says that both are stopping, not stopped.
#[test]
fn what_is_being_stopped_is_said_so_and_ends_in_order() {
    if !Path::new("/bin/sh").exists() || !setup::sockets() || !doze_os::process::sweep_needed() {
        return;
    }
    for killed in [false, true] {
        // Linux tells all of them to stop the moment the daemon is gone: there is no order left to keep.
        if killed && doze_os::process::leader_dies_with_parent() {
            continue;
        }
        let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
        host.daemon_exe = Some(sb.program());
        let file = |name: &str| sb.root.join(name);
        let (broker, worker, seen) = (file("broker"), file("worker"), file("seen"));
        let quiet = "exec 2>/dev/null; trap";
        let wait = "while :; do (trap '' TERM INT; exec sleep 0.1); done";
        let hcl = format!(
            r#"stack = "shop"
home = "{home}"

app "broker" {{
  run = "{quiet} 'rm -f {broker}; exit 0' TERM INT; echo $$ > {broker}; {wait}"
}}

app "worker" {{
  after = [app.broker]
  run   = "{quiet} 'sleep 1.5; if [ -e {broker} ]; then echo up > {seen}; else echo gone > {seen}; fi; exit 0' TERM INT; echo $$ > {worker}; {wait}"
}}
"#,
            home = sb.home().display(),
            broker = broker.display(),
            worker = worker.display(),
            seen = seen.display(),
        );
        std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
        let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
        let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
        let daemon = doze_projects::daemon_pid(&key).map(|p| p.pid).unwrap();
        let _reap = Reap(vec![daemon, first_start(&broker), first_start(&worker)]);
        assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
        if killed {
            doze_os::process::kill(daemon).unwrap();
            assert!(gone_within(daemon, Duration::from_secs(10)));
        }
        let mut down = fixture::program::doze(&sb.home());
        down.args(["--json", "down"]).current_dir(sb.project());
        let down = down.stdout(std::process::Stdio::piped()).spawn().unwrap();
        let from = Instant::now();
        let status = loop {
            let status = fixture::run(&sb, &host, Terminals::default(), false, &["status"]).stdout;
            if status.contains("doze is stopping") {
                break status;
            }
            assert!(
                from.elapsed() < Duration::from_secs(10),
                "{killed}: {status}"
            );
        };
        let of = |name: &str| status.lines().find(|l| l.contains(name)).unwrap();
        assert!(of("worker").contains("stopping"), "{killed}: {status}");
        assert!(of("broker").contains("stopping"), "{killed}: {status}");
        let out = down.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{killed}: {said}");
        let said: serde_json::Value = serde_json::from_str(&said).unwrap();
        assert!(
            said.to_string().contains("\"stopped\":true"),
            "{killed}: {said}"
        );
        assert_eq!(std::fs::read_to_string(&seen).unwrap(), "up\n", "{killed}");
    }
}

/// Which containers a stack has is in its doze.hcl: with one that does not load nobody can look for them, and that is said
/// where an engine runs.
#[test]
fn containers_that_cannot_be_looked_for_are_said() {
    let two = two::Two::new();
    let words = "its containers were not looked at";
    let doze = |args: &[&str]| two.ok("shop", args);
    assert!(!doze(&["down"]).contains(words));
    std::fs::write(two.config("shop"), "stack = \"shop\"\ncontainer \"db\" {").unwrap();
    assert!(doze(&["down"]).contains(words));
    assert!(doze(&["down", "--dry-run"]).contains(words));
}

/// With the stack's lock held by something `down` cannot prove to be the daemon, it neither stops what the records
/// name nor clears the socket and the pid file, and it fails saying so: it never says "not running" under a held
/// lock. Once the lock is free it does both.
#[test]
fn down_touches_nothing_while_a_daemon_holds_the_lock() {
    if !Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    // What the app starts is recorded with it, and no system ends that with the daemon.
    let file = sb.root.join("helper.pid");
    let first = format!("sleep 300 & echo $! > {};", file.display());
    stack_with(&sb, &first);
    let (mut reap, old) = up_then_kill_the_daemon(&sb, &host);
    let helper: u32 = lines(&file)[0].parse().unwrap();
    reap.0.push(helper);
    let app_was_left = doze_os::process::alive(old);
    assert_eq!(app_was_left, !doze_os::process::leader_dies_with_parent());
    assert!(doze_os::process::alive(helper));
    let socket =
        doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl")).socket();
    assert!(socket.exists(), "a killed daemon leaves its socket");
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    assert!(
        key.pid_file().exists(),
        "a killed daemon leaves its pid file"
    );
    let held = std::fs::OpenOptions::new()
        .write(true)
        .open(key.dir().join("run/doze.daemon.lock"))
        .unwrap();
    held.try_lock().unwrap();

    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    let said = format!("{}{}", down.stdout, down.stderr);
    assert_ne!(down.code, 0, "{said}");
    assert!(said.contains("nothing was stopped or removed"), "{said}");
    assert!(!said.contains("not running"), "{said}");
    assert!(key.pid_file().exists(), "the pid file was cleared");
    assert!(socket.exists(), "the socket was cleared");
    assert!(doze_os::process::alive(helper), "the helper was stopped");
    assert_eq!(
        doze_os::process::alive(old),
        app_was_left,
        "the app was stopped"
    );

    // Said, not only closed: a program that another test starts at this moment has the file open too.
    held.unlock().unwrap();
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert!(gone_within(old, Duration::from_secs(1)));
    assert!(ends_within(helper, Duration::from_secs(1)));
    assert!(!key.pid_file().exists() && !socket.exists());
}

/// A step of the clock after a daemon started (a VM whose host slept, the first time sync after a boot) makes the
/// daemon seem to have started long after its pid file was written. `down` still knows it: the daemon holds the
/// stack's lock and its pid is written there.
#[test]
fn down_knows_its_daemon_whatever_the_clocks_say() {
    if !Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    stack(&sb);
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let daemon = doze_projects::daemon_pid(&key).map(|p| p.pid).unwrap();
    let _reap = Reap(vec![daemon]);
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    assert_eq!(
        doze_daemon::lock_holder(key.dir()),
        doze_daemon::LockHolder::Named {
            pid: daemon,
            mark: doze_os::identity::mark(daemon)
        }
    );
    // As the pid file looks once the clock has been stepped forward an hour.
    let earlier = std::time::SystemTime::now() - Duration::from_secs(3600);
    let file = std::fs::File::options()
        .write(true)
        .open(key.pid_file())
        .unwrap();
    file.set_modified(earlier).unwrap();
    drop(file);

    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}\n{}", down.stdout, down.stderr);
    assert!(gone_within(daemon, Duration::from_secs(10)));
    assert_eq!(
        doze_daemon::lock_holder(key.dir()),
        doze_daemon::LockHolder::Nobody
    );
}
