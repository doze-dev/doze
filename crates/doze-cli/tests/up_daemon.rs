//! `doze up`, `run` and `sync` with the real daemon: the built `doze` started as the stack's daemon (D1's
//! `__daemon`) and stopped again, its state folder followed, its signals passed on.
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

fn record(sb: &fixture::Sandbox) -> doze_projects::Project {
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    doze_projects::load(key.dir()).unwrap().expect("no record")
}

/// The real thing: `up` starts the built `doze` as the stack's daemon (D1's `__daemon`), wakes the app, and `down`
/// stops it, leaving no process, socket or pid file.
#[test]
fn up_starts_the_daemon_and_down_stops_it() {
    if !std::path::Path::new("/bin/sh").exists() || !setup::sockets() {
        return; // the app's run line goes through `sh -c`; Windows runs commands its own way (W)
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let marker = sb.root.join("web.ran");
    // `home` keeps the daemon in the sandbox whatever this process's environment says (never ~/.doze).
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"echo up > {} && exec sleep 600\"\n}}\n",
        sb.home().display(),
        marker.display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let pid = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let _reap = Reap(pid); // a failed assert below still stops the daemon
    let stop = |pid: Option<u32>| {
        if let Some(pid) = pid.filter(|p| doze_os::process::alive(*p)) {
            let _ = doze_os::process::terminate(pid);
        }
    };
    if up.code != 0 {
        stop(pid);
        panic!("{}\n{}", up.stdout, up.stderr);
    }
    assert!(up.stdout.contains("✓ web awake"), "{}", up.stdout);
    assert!(marker.exists(), "the app ran");
    assert!(record(&sb).last_up.is_some());
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["--json", "down"]);
    if down.code != 0 {
        stop(pid);
    }
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert!(down.stdout.contains("\"stopped\": true"), "{}", down.stdout);
    assert!(
        pid.is_some_and(|p| !doze_os::process::alive(p)),
        "the daemon is gone"
    );
    assert!(!key.socket().exists() && !key.pid_file().exists());
}

/// `doze run`: the daemon is started first, then the command runs (here the host records it), with `--env` too.
#[test]
fn run_starts_the_daemon_then_the_command() {
    if !std::path::Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let env = fixture::run(
        &sb,
        &host,
        Terminals::default(),
        false,
        &["run", "--env", "--", "true"],
    );
    // --env: the modules' variables (an app stack answers none), then the command.
    assert_eq!(env.code, 0, "{}", env.stderr);
    let ran = fixture::run(
        &sb,
        &host,
        Terminals::default(),
        false,
        &["run", "--", "mytool", "a", "b"],
    );
    let pid = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let _reap = Reap(pid); // a failed assert below still stops the daemon
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(pid.is_some(), "the daemon was started");
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert_eq!(
        host.spawned.borrow().last().cloned().unwrap_or_default(),
        ["run mytool", "a", "b"]
    );
}

/// An instance whose port something else listens on is failed, not asleep: the daemon keeps running, `up` says why
/// (the address) and exits non-zero, and `status` shows it failed with that reason.
#[test]
fn a_taken_port_fails_the_instance_honestly() {
    if !std::path::Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    // Something else holds the port first, for the whole test.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\ndefaults {{\n  names = false\n}}\n\napp \"web\" {{\n  run  = \"exec sleep 600\"\n  port = {port}\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let pid = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let _reap = Reap(pid); // a failed assert below still stops the daemon
    let why = format!("web cannot listen on 127.0.0.1:{port}");
    assert_ne!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    assert!(!up.stdout.contains("✓ web awake"), "{}", up.stdout);
    assert!(
        up.stderr.contains(&why) || up.stdout.contains(&why),
        "{}\n{}",
        up.stdout,
        up.stderr
    );
    // Who has it, where the system can say (this test does), and what to do.
    let said = format!("{}{}", up.stdout, up.stderr);
    if doze_os::which::which("lsof").is_some() {
        let who = format!("127.0.0.1:{port} is held by ");
        assert!(said.contains(&who), "{said}");
        assert!(
            said.contains(&format!("pid {}", std::process::id())),
            "{said}"
        );
    }
    assert!(said.contains("another port in doze.hcl"), "{said}");
    assert!(
        pid.is_some_and(doze_os::process::alive),
        "the daemon keeps running"
    );
    let status = fixture::run(
        &sb,
        &host,
        Terminals::default(),
        false,
        &["--json", "status"],
    );
    assert_eq!(status.code, 0, "{}", status.stderr);
    let v: serde_json::Value = serde_json::from_str(&status.stdout).unwrap();
    let web = v["data"]["services"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["name"] == "web"))
        .cloned()
        .unwrap_or_else(|| panic!("no web in {}", status.stdout));
    assert_eq!(web["state"], "failed", "{web}");
    assert!(status.stdout.contains(&why), "{}", status.stdout);
    let shown = fixture::run(&sb, &host, Terminals::default(), false, &["status"]);
    assert!(
        shown
            .stdout
            .contains(&format!("127.0.0.1:{port} is held by "))
            || shown.stdout.contains(&why),
        "{}",
        shown.stdout
    );
    drop(taken);
    a_freed_port_is_taken_up(&sb, &host, port, &why);
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
}

/// The holder of `port` is stopped, as the person was told to: the next up opens the port and starts `web` (this app then
/// never listens on the port it is given, which is another matter, and not waited for).
fn a_freed_port_is_taken_up(sb: &fixture::Sandbox, host: &fixture::FakeHost, port: u16, why: &str) {
    let again = fixture::run(
        sb,
        host,
        Terminals::default(),
        false,
        &["--timeout", "2s", "up"],
    );
    let said = format!("{}{}", again.stdout, again.stderr);
    assert!(!said.contains("cannot listen"), "{said}");
    let shown = fixture::run(sb, host, Terminals::default(), false, &["status"]);
    assert!(!shown.stdout.contains(why), "{}", shown.stdout);
    let front = std::net::TcpStream::connect(("127.0.0.1", port));
    assert!(front.is_ok(), "doze listens there now");
}

/// Stops the daemon a test started (by its exact pid, while it lives) however the test ends.
struct Reap(Option<u32>);

impl Drop for Reap {
    fn drop(&mut self) {
        if let Some(pid) = self.0.filter(|p| doze_os::process::alive(*p)) {
            let _ = doze_os::process::terminate(pid);
        }
    }
}

/// A doze.hcl that moves the state folder (`data_dir`): `up` starts the daemon there and finds its socket there, the
/// record is written there, and `down` stops it there (audit 2, major 1, closed).
#[test]
fn a_moved_state_folder_is_followed() {
    if !std::path::Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let elsewhere = sb.root.join("elsewhere");
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\ndata_dir = \"{}\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n",
        sb.home().display(),
        elsewhere.display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::new(&elsewhere);
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let pid = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let _reap = Reap(pid);
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    assert!(up.stdout.contains("✓ web awake"), "{}", up.stdout);
    assert!(
        pid.is_some(),
        "the daemon's pid file is in the moved folder"
    );
    assert!(
        doze_projects::load(&elsewhere)
            .unwrap()
            .is_some_and(|r| r.last_up.is_some())
    );
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["--json", "down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert!(down.stdout.contains("\"stopped\": true"), "{}", down.stdout);
    assert!(!key.socket().exists() && !key.pid_file().exists());
}

/// An edit since the stack started: `sync` cannot apply it, and says so with a failure, dry run too. `doze up` takes it.
#[test]
fn sync_after_an_edit_is_never_up_to_date() {
    if !std::path::Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n",
        sb.home().display()
    );
    let file = sb.project().join("doze.hcl");
    std::fs::write(&file, &hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &file);
    let run = |args: &[&str]| fixture::run(&sb, &host, Terminals::default(), false, args);
    let up = run(&["up"]);
    let _reap = Reap(doze_projects::daemon_pid(&key).map(|p| p.pid));
    assert_eq!(up.code, 0, "{}", up.stderr);
    assert_eq!(run(&["sync"]).code, 0);
    std::fs::write(
        &file,
        format!("{hcl}\napp \"mail\" {{\n  run = \"exec sleep 600\"\n}}\n"),
    )
    .unwrap();
    for args in [&["sync"][..], &["sync", "-y"], &["sync", "--dry-run"]] {
        let sync = run(args);
        assert_eq!(sync.code, 1, "{args:?}: {}", sync.stdout);
        assert!(!sync.stdout.contains("up to date"), "{}", sync.stdout);
        assert!(
            sync.stderr.contains("mail is new in doze.hcl") && sync.stderr.contains("fix: doze up"),
            "{}",
            sync.stderr
        );
    }
    // The edit is another block's.
    assert_eq!(run(&["sync", "web"]).code, 0);
    assert_eq!(run(&["up"]).code, 0);
    let _reap = Reap(doze_projects::daemon_pid(&key).map(|p| p.pid));
    assert_eq!(run(&["sync"]).code, 0);
    assert_eq!(run(&["down"]).code, 0);
}

/// `sync` stops the daemon only when it started it itself: with doze stopped, the daemon it starts for the plan is gone
/// after; with a stack someone else runs (`up` here), the same sync leaves it running.
#[test]
fn sync_stops_only_the_daemon_it_started() {
    if !std::path::Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));

    let sync = fixture::run(&sb, &host, Terminals::default(), false, &["sync", "-y"]);
    assert_eq!(sync.code, 0, "{}", sync.stderr);
    assert!(
        sync.stderr
            .contains("started the doze daemon for doze sync"),
        "{}",
        sync.stderr
    );
    assert!(
        !key.pid_file().exists() && !key.socket().exists(),
        "the daemon sync started is stopped after it"
    );

    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let pid = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let _reap = Reap(pid);
    assert_eq!(up.code, 0, "{}", up.stderr);
    let sync = fixture::run(&sb, &host, Terminals::default(), false, &["sync", "-y"]);
    assert_eq!(sync.code, 0, "{}", sync.stderr);
    assert!(
        !sync.stderr.contains("started the doze daemon"),
        "{}",
        sync.stderr
    );
    assert!(
        pid.is_some_and(doze_os::process::alive),
        "a daemon sync did not start is left running"
    );
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
}

/// `doze run` as a person's IDE meets it: a SIGINT sent to doze alone (`kill -INT <doze>`, an IDE's stop) reaches the
/// command, once, and doze exits with the command's code. Before, doze took it and the command never heard it.
///
/// The command is `sh` counting its SIGINTs and exiting with 40 + the count. It waits in the `wait` builtin on a
/// background `sleep`, which a trapped signal always breaks off; a loop of foreground `sleep`s would not do, as bash
/// 3.2 (macOS's `sh`) can drop a trapped SIGINT that lands between reaping one and putting its trap back (see
/// doze-os's `tests/foreground.rs`). doze starts as the daemon does (`spawn_detached_child`: a session of its own, the
/// stop signals at their defaults): started with `std::process::Command` alone, it would inherit the test's SIGINT
/// disposition, and a test run as a background job of a script (`cargo test … &`, as parallel runs under load are)
/// has SIGINT ignored. doze then starts the command ignoring it too, as a shell's job does, the trap cannot be set,
/// and the test failed with 40 every time.
#[cfg(unix)]
#[test]
fn a_sigint_sent_to_doze_run_alone_reaches_the_command() {
    if !setup::sockets() {
        return;
    }
    let (sb, _, _) = setup::prepare(&["project bare".to_owned()]);
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let mark = sb.root.join("ready");
    // Waits for the INT itself, not for a 5 s sleep: exit 40 (main 198d2d4d9) was the sleep ending before a loaded
    // runner delivered the signal. WHY 60 s: only a lost signal ends it that way, still as 40.
    let script = format!(
        "n=0; trap 'n=$((n+1))' INT; sleep 60 & : > '{}'; until [ $n -gt 0 ] || wait; do :; done; kill $! 2>/dev/null; exit $((40+n))",
        mark.display()
    );
    let mut cmd = fixture::program::doze(&sb.home());
    cmd.args(["run", "--", "/bin/sh", "-c", &script])
        .current_dir(sb.project())
        .env("DOZE_ZONE", "off")
        .env("DOZE_NO_UPDATE_NOTIFIER", "1")
        .stdin(std::process::Stdio::null());
    let mut doze = doze_os::detach::spawn_detached_child(cmd).unwrap();
    let t0 = std::time::Instant::now();
    while !mark.exists() && t0.elapsed() < std::time::Duration::from_secs(20) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let pid = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let _reap = Reap(pid);
    // The mark is enough: the command writes it once its trap is set, and doze's handlers are in before it starts.
    assert!(mark.exists(), "the command never started");
    let doze_pid = doze.id().to_string();
    let _ = std::process::Command::new("kill")
        .args(["-INT", &doze_pid])
        .status();
    let status = doze.wait().unwrap();
    let down = fixture::run(
        &sb,
        &fixture::FakeHost::default(),
        Terminals::default(),
        false,
        &["down"],
    );
    assert_eq!(status.code(), Some(41), "{status}");
    assert_eq!(down.code, 0, "{}", down.stderr);
}

/// `doze up` as the real binary, in its own sandbox, with `DOZE_TEST_SLOW_START` (a debug daemon's slow start, see
/// `doze_daemon::entry::SLOW_START_VAR`) set to `slow`; its exit code, stdout and stderr, and how long it took.
#[cfg(unix)]
fn up_slowly(
    sb: &fixture::Sandbox,
    slow: &str,
) -> (Option<i32>, String, String, std::time::Duration) {
    let t = std::time::Instant::now();
    let out = fixture::program::doze(&sb.home())
        .args(["up", "web"])
        .current_dir(sb.project())
        .env("DOZE_ZONE", "off")
        .env("DOZE_NO_UPDATE_NOTIFIER", "1")
        .env("DOZE_TEST_SLOW_START", slow)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        t.elapsed(),
    )
}

#[cfg(unix)]
fn slow_stack() -> (fixture::Sandbox, doze_projects::StackKey) {
    let (sb, _, _) = setup::prepare(&["project bare".to_owned()]);
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    (sb, key)
}

/// A first `up` on a fresh doze home: the daemon fetches the stack's modules before it serves, and on a slow network
/// that outlasts the 10 s a start used to be given (2026-11-24: `up` failed with an empty "recent log" while the
/// daemon went on to serve). While its fetch child says a download is under way the start is waited for, and what it
/// says is relayed, so the wait has a reason on screen.
#[cfg(unix)]
#[test]
fn a_first_up_waits_out_a_slow_module_download_and_says_so() {
    if !setup::sockets() {
        return;
    }
    let (sb, key) = slow_stack();
    let (code, stdout, stderr, took) = up_slowly(&sb, "13,download");
    let _reap = Reap(doze_projects::daemon_pid(&key).map(|p| p.pid));
    assert_eq!(code, Some(0), "{stdout}\n{stderr}");
    assert!(took >= std::time::Duration::from_secs(13), "{took:?}");
    assert!(
        stderr.contains("› fetching module doze/slow from a test registry…"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("download done"),
        "only the slow part is relayed: {stderr}"
    );
    assert!(stdout.contains("✓ web awake"), "{stdout}");
    let down = fixture::run(
        &sb,
        &fixture::FakeHost::default(),
        Terminals::default(),
        false,
        &["down"],
    );
    assert_eq!(down.code, 0, "{}", down.stderr);
}

/// A daemon that says nothing and does not serve has not started: after 10 s of silence `up` fails, says so in words
/// (not an empty "recent log"), and names the daemon it left, which this test then ends.
#[cfg(unix)]
#[test]
fn a_silent_stuck_daemon_still_fails_with_a_clear_message() {
    if !setup::sockets() {
        return;
    }
    let (sb, _key) = slow_stack();
    let (code, stdout, stderr, took) = up_slowly(&sb, "60");
    let pid: Option<u32> = stderr
        .split("(pid ")
        .nth(1)
        .and_then(|r| r.split(',').next())
        .and_then(|p| p.parse().ok());
    if let Some(pid) = pid.filter(|p| doze_os::process::alive(*p)) {
        // Its stop handler waits for it to serve: ended outright (it is this test's, and runs nothing yet).
        let _ = doze_os::process::kill(pid);
    }
    assert_ne!(code, Some(0), "{stdout}\n{stderr}");
    assert!(
        took >= std::time::Duration::from_secs(10) && took < std::time::Duration::from_secs(40),
        "{took:?}"
    );
    assert!(pid.is_some(), "the daemon left running is named: {stderr}");
    assert!(
        stderr.contains(
            "did not come up: it wrote nothing for 10s; its log has nothing from this start"
        ),
        "{stderr}"
    );
}

/// `up` on a stack that cannot load: what is wrong is said, and no report on doze is asked for.
#[cfg(unix)]
fn refused(hcl: &str, registry: &str) -> (Option<i32>, String) {
    let (sb, _, _) = setup::prepare(&["project bare".to_owned()]);
    std::fs::create_dir_all(sb.home().join("shared")).unwrap();
    std::fs::write(sb.home().join("shared/names-off"), "").unwrap();
    let head = format!(
        "stack = \"shop\"\nhome = \"{}\"\ndefaults {{\n  names = false\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), head + hcl).unwrap();
    let out = fixture::program::doze(&sb.home())
        .arg("up")
        .current_dir(sb.project())
        .env("DOZE_REGISTRY", registry)
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[cfg(unix)]
#[test]
fn with_no_network_a_module_that_is_not_here_is_not_blamed_on_the_file() {
    if !setup::sockets() {
        return;
    }
    // Nothing listens there.
    let (code, said) = refused("module aws \"aws\" {}\n", "http://127.0.0.1:9");
    assert_eq!(
        code,
        Some(doze_cli::exit::Exit::Machine.code().into()),
        "{said}"
    );
    for part in [
        "error[DZ0201]: the aws module could not be downloaded, so nothing was started",
        "doze/aws/index.yaml",
        "127.0.0.1",
        "doze.hcl is fine",
        "check the network",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    for blame in ["mistake", "doze bug"] {
        assert!(!said.contains(blame), "{blame}: {said}");
    }
}

#[cfg(unix)]
#[test]
fn two_blocks_on_one_port_are_said_as_lint_says_them() {
    if !setup::sockets() {
        return;
    }
    let app = |n: &str| format!("app \"{n}\" {{\n  run = \"sleep 600\"\n  port = 23111\n}}\n");
    let (_, said) = refused(&(app("a") + &app("b")), "http://127.0.0.1:9");
    assert!(said.contains("error[DZ0301]: port conflict"), "{said}");
    assert!(
        !said.contains("doze bug") && !said.contains("daemon"),
        "{said}"
    );
}
