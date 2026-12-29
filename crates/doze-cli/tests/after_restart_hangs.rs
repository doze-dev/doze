//! A project that came back after a restart, or should have, beside something that hangs or was saved meanwhile: a disk, the
//! containers engine, the project's own daemon, an `env_file`.
#![cfg(unix)] // WHY: the login item and the boot id are not made for Windows yet
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "support/computer.rs"]
mod computer;
#[path = "support/program.rs"]
mod program;

use computer::{Computer, On, free, until};
use doze_containers_client::fake::FakeEngine;
use doze_desk::act::{Cli, StackAction};
use std::net::TcpStream;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

fn signal(pid: u32, name: &str) {
    let done = Command::new("kill").args([name, &pid.to_string()]).status();
    assert!(done.unwrap().success());
}

/// Whoever opens it to read waits for ever.
fn a_pipe_at(file: &Path) {
    std::fs::remove_file(file).unwrap();
    let made = Command::new("mkfifo").arg(file).status();
    assert!(made.unwrap().success());
}

/// It did not come back, for the reason `why`.
fn is_left_down(p: &On<'_>, why: &str) {
    let said = p.record().not_back().unwrap_or("nothing said").to_owned();
    assert!(!p.runs() && said.contains(why), "{said}");
}

/// The disk of one takes every question and answers none, as a network disk that is away does.
#[test]
fn a_folder_that_does_not_answer_holds_up_no_other_project() {
    let c = Computer::new("disk");
    let (hangs, fine) = (c.project("hangs"), c.project("fine"));
    for p in [&hangs, &fine] {
        p.up();
        p.power_loss();
    }
    a_pipe_at(&hangs.dir.join("doze.hcl"));
    let from = Instant::now();
    c.restarts();
    assert!(from.elapsed() < Duration::from_secs(30));
    is_left_down(&hangs, "did not answer");
    fine.is_back_asleep();
    let config = hangs.record().config;
    // While it still hangs, whoever looks is told, and does not wait with it.
    for look in [&["status", "-c", &config][..], &["doctor", "--look"]] {
        let from = Instant::now();
        let said = c.doze_in(&c.root, look).said;
        assert!(from.elapsed() < Duration::from_secs(30), "{look:?}");
        assert!(
            said.contains("did not come back") && said.contains("did not answer"),
            "{look:?}: {said}"
        );
        assert!(said.contains("doze up"), "{look:?}: {said}");
    }
    // It can be taken down all the same, and is not tried again then.
    let down = c.doze_in(&c.root, &["down", "-c", &config]);
    assert!(down.ok, "{}", down.said);
    assert_eq!(hangs.record().not_back(), None);
}

/// `-c <folder>` reads every file of it: with doze.hcl alone, half of the project would be back.
#[test]
fn a_folder_that_was_read_whole_comes_back_whole() {
    let c = Computer::new("whole");
    let p = c.project("shop");
    let port = free();
    let more = format!(
        "app \"api\" {{\n  run = \"echo up | tee api.ran && exec sleep 600\"\n  port = {port}\n  ready = log(\"up\")\n}}\n"
    );
    std::fs::write(p.dir.join("apps.hcl"), more).unwrap();
    let folder = p.dir.to_str().unwrap();
    let up = c.doze_in(&c.root, &["up", "-c", folder]);
    assert!(up.ok, "{}", up.said);
    p.power_loss();
    std::fs::remove_file(p.dir.join("api.ran")).unwrap();
    c.restarts();
    assert_eq!(p.record().not_back(), None);
    drop(TcpStream::connect(("127.0.0.1", port)).expect("api did not come back"));
    until("a connection wakes api", || p.ran("api"));
}

/// Its container `db` gets its password of `db.env`, and its app `web` a key of `web.env`.
fn with_env_files(p: &On<'_>) {
    std::fs::write(p.dir.join("db.env"), "PASSWORD=canary-one\n").unwrap();
    std::fs::write(p.dir.join("web.env"), "KEY=one\n").unwrap();
    p.write(&format!(
        "\ncontainer \"db\" {{\n  image = \"echo:1\"\n  port = {}\n  env_file = \"db.env\"\n}}\n\
         \napp \"key\" {{\n  run = \"echo $KEY > key.ran && echo up && exec sleep 600\"\n  port = {}\n  ready = log(\"up\")\n  env_file = \"web.env\"\n}}\n",
        free(),
        free()
    ));
}

fn key(p: &On<'_>) -> String {
    let said = std::fs::read_to_string(p.dir.join("key.ran")).unwrap_or_default();
    said.trim().to_owned()
}

/// Its first use would make the container again, and what it holds outside its volumes would be gone without a yes.
#[test]
fn a_container_with_another_env_file_waits_for_a_person() {
    let c = Computer::new("envfile");
    let p = c.project("shop");
    with_env_files(&p);
    p.doze(&["up"]);
    p.power_loss();
    std::fs::write(p.dir.join("db.env"), "PASSWORD=canary-two\n").unwrap();
    c.restarts();
    is_left_down(&p, "the env_file of db");
    for command in [&["status"][..], &["doctor", "--look"]] {
        let said = p.doze(command).said;
        assert!(said.contains("the env_file of db"), "{command:?}: {said}");
        assert!(!said.contains("canary"), "{command:?}: {said}");
    }
    // As it was, it comes back.
    std::fs::write(p.dir.join("db.env"), "PASSWORD=canary-one\n").unwrap();
    c.restarts();
    p.is_back_asleep();
}

/// An app is started anew with every wake, so nothing is lost by the save: it holds up nothing, and wakes nothing.
#[test]
fn an_apps_env_file_that_is_saved_counts_from_its_first_use() {
    let c = Computer::new("appenv");
    let p = c.project("shop");
    with_env_files(&p);
    p.doze(&["up"]);
    until("key ran", || key(&p) == "one");
    p.power_loss();
    let _ = std::fs::remove_file(p.dir.join("key.ran"));
    std::fs::write(p.dir.join("web.env"), "KEY=two\n").unwrap();
    c.restarts();
    assert!(p.runs(), "{:?}", p.record().not_back());
    // And once more while it is back and nobody has used it.
    std::fs::write(p.dir.join("web.env"), "KEY=three\n").unwrap();
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(key(&p), "", "the save woke it");
    let woke = p.doze(&["wake", "key"]);
    assert!(woke.ok, "{}", woke.said);
    until("it has the last value", || key(&p) == "three");
}

/// Each word of a person to a project that is back and that nobody has used, while the containers engine hangs.
#[test]
fn the_engine_hangs_and_the_project_is_back_all_the_same() {
    let c = Computer::new("silent");
    let run = c.root.join("engine");
    let hello = "{\"hello\": {\"proto\": 1, \"version\": \"0.1.10\"}}\n";
    let at: &'static str = run.to_string_lossy().into_owned().leak();
    c.env.replace(vec![("DOZE_CONTAINERS_RUN", at)]);
    let p = c.project("shop");
    with_env_files(&p);
    // No engine is there yet: db does not start.
    p.doze(&["up"]);
    p.power_loss();
    let engine = FakeEngine::start(Path::new(at), hello).unwrap();
    engine.hold("hello");
    let from = Instant::now();
    c.restarts();
    assert!(from.elapsed() < Duration::from_secs(15));
    assert!(p.runs(), "{:?}", p.record().not_back());
    let status = p.doze(&["status"]).said;
    assert!(status.contains("does not answer"), "{status}");
    assert!(!p.ran("web") && !p.ran("worker"), "a look woke it");
    // Whether db sleeps nobody can say. The rest does, and that holds for the next start too.
    let slept = p.doze(&["sleep"]);
    assert!(
        !slept.ok && slept.said.contains("does not answer"),
        "{}",
        slept.said
    );
    p.doze(&["up", "web"]);
    until("web ran", || p.ran("web"));
    p.power_loss();
    c.restarts();
    assert!(p.runs(), "{:?}", p.record().not_back());
    drop(TcpStream::connect(("127.0.0.1", p.port)).unwrap());
    until("web wakes", || p.ran("web"));
    std::thread::sleep(Duration::from_millis(400));
    assert!(!p.ran("worker"), "a person put it to sleep");
    // Nobody saw db stop. That is said, and the person's word counts all the same.
    let from = Instant::now();
    let down = p.doze(&["down"]);
    assert!(from.elapsed() < Duration::from_secs(40));
    assert!(
        !down.ok && down.said.contains("may run on"),
        "{}",
        down.said
    );
    assert!(!down.said.contains("doze stopped"), "{}", down.said);
    assert!(!p.runs());
    c.restarts();
    assert!(!p.runs(), "a person took it down");
}

/// The computer goes off while it hangs: that `down` did not end well either, and the project comes back.
#[test]
fn a_stop_for_the_shutdown_that_did_not_end_well_brings_it_back() {
    let c = Computer::new("off");
    let run = c.root.join("engine");
    let hello = "{\"hello\": {\"proto\": 1, \"version\": \"0.1.10\"}}\n";
    let at: &'static str = run.to_string_lossy().into_owned().leak();
    c.env.replace(vec![("DOZE_CONTAINERS_RUN", at)]);
    let p = c.project("shop");
    with_env_files(&p);
    p.doze(&["up"]);
    let engine = FakeEngine::start(Path::new(at), hello).unwrap();
    engine.hold("hello");
    // The app asks again while something may still run.
    for _ in 0..2 {
        assert!(!p.doze(&["down", "--for-shutdown"]).ok);
        assert!(!p.runs());
    }
    p.forget_what_ran();
    c.restarts();
    assert!(p.runs(), "{:?}", p.record().not_back());
}

/// The daemon that brought it back hangs: it is said, nothing waits for ever, and `down --now` ends it for good.
#[test]
fn a_daemon_that_came_back_and_hangs_is_ended_by_down_now() {
    let c = Computer::new("frozen");
    let p = c.project("shop");
    p.up();
    p.power_loss();
    c.restarts();
    let pid = p.pid().unwrap();
    signal(pid, "-STOP");
    for args in [&["up"][..], &["status"]] {
        let from = Instant::now();
        let ran = p.doze(args);
        let took = from.elapsed();
        assert!(took < Duration::from_secs(20), "{args:?}: {took:?}");
        let said = !ran.ok && ran.said.contains("doze down --now");
        assert!(said, "{args:?}: {}", ran.said);
    }
    let down = p.doze(&["down", "--now"]);
    assert!(down.ok, "{}", down.said);
    assert!(!doze_os::process::alive(pid) && !p.runs());
    c.restarts();
    assert!(!p.runs(), "a person took it down");
}

/// Neither `down` has anything to wait for.
#[test]
fn what_nobody_used_goes_down_and_stays_down() {
    let c = Computer::new("unused");
    let p = c.project("shop");
    for args in [&["down"][..], &["down", "--now"]] {
        p.up();
        p.power_loss();
        c.restarts();
        assert!(p.is("web", "asleep"));
        let down = p.doze(args);
        assert!(
            down.ok && down.said.contains("doze stopped"),
            "{}",
            down.said
        );
        assert!(!p.ran("web") && !p.runs());
        c.restarts();
        assert!(!p.runs(), "{args:?}");
    }
}

/// The `doze` that the app runs, on this computer.
fn apps(c: &Computer) -> Cli {
    use std::os::unix::fs::PermissionsExt as _;
    let program = c.root.join("app-doze");
    let text = format!(
        "#!/bin/sh\nexport {3}=1 HOME='{0}' DOZE_TEST_LOGIN='{0}' DOZE_TEST_BOOT='{1}' DOZE_ZONE=off DOCKER_HOST=unix:///nowhere\nunset CI DOZE_REAL_MACHINE\nexec '{2}' \"$@\"\n",
        c.root.display(),
        c.boot.borrow(),
        program::BUILT,
        doze_os::guard::UNDER_TEST
    );
    std::fs::write(&program, text).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let home = c.home();
    Cli { program, home }
}

/// The app's own Stop of a project that came back: its folder is gone, or its disk hangs. A person said it, so it stays down
/// when the folder is there again.
#[test]
fn the_apps_stop_ends_it_for_good_without_its_folder() {
    let c = Computer::new("app");
    for hangs in [false, true] {
        let p = c.project(if hangs { "hangs" } else { "gone" });
        p.up();
        p.power_loss();
        c.restarts();
        assert!(p.runs(), "{:?}", p.record().not_back());
        let (record, file) = (p.record(), p.dir.join("doze.hcl"));
        let key = doze_projects::StackKey::new(record.dir());
        let away = p.dir.with_extension("away");
        match hangs {
            true => a_pipe_at(&file),
            false => std::fs::rename(&p.dir, &away).unwrap(),
        }
        let from = Instant::now();
        let mut without = Vec::new();
        let stack = ("shop", p.dir.as_path(), &key);
        let done = apps(&c).stack(&StackAction::Down, stack, &mut without);
        assert_eq!(done, Ok(()), "hangs: {hangs}");
        assert!(from.elapsed() < Duration::from_secs(20));
        assert_eq!(doze_daemon::state_folder::identify(record.dir()), None);
        match hangs {
            true => {
                std::fs::remove_file(&file).unwrap();
                p.write("");
            }
            false => std::fs::rename(&away, &p.dir).unwrap(),
        }
        c.restarts();
        assert!(!p.runs(), "hangs: {hangs}: a person took it down");
    }
}

/// The refusal of a container, on one line however it is laid out.
fn refusal(said: &str) -> String {
    let words: Vec<&str> = said.split_whitespace().collect();
    let said = words.join(" ");
    let from = said
        .find("its env_file")
        .unwrap_or_else(|| panic!("not said: {said}"));
    let end = "Then run doze up";
    let to = said[from..]
        .find(end)
        .unwrap_or_else(|| panic!("no way out: {said}"));
    said[from..from + to + end.len()].to_owned()
}

/// The `env_file` of a container is a pipe, or no text: the project is there all the same, and the container says the same at
/// `up`, at a wake and at its first use after a restart.
#[test]
fn a_container_whose_env_file_cannot_be_read_says_the_same_everywhere() {
    let c = Computer::new("unread");
    let p = c.project("shop");
    with_env_files(&p);
    let file = p.dir.join("db.env");
    for pipe in [false, true] {
        match pipe {
            true => a_pipe_at(&file),
            false => std::fs::write(&file, b"PASSWORD=\xff canary\n").unwrap(),
        }
        let up = p.doze(&["up"]);
        assert!(!up.ok);
        let at_up = refusal(&up.said);
        assert!(!up.said.contains("canary"), "{}", up.said);
        assert_eq!(refusal(&p.doze(&["wake", "db"]).said), at_up);
        // The table has room for the reason.
        let status = p.doze(&["status"]).said;
        let why = at_up.split(" fix: ").next().unwrap();
        assert!(status.contains(why), "{status}");
        p.power_loss();
        c.restarts();
        assert!(p.runs(), "{:?}", p.record().not_back());
        assert_eq!(refusal(&p.doze(&["wake", "db"]).said), at_up);
        assert!(p.doze(&["down"]).ok);
    }
}
