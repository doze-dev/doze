//! `doze uninstall` while something of doze runs: the app, a project with a real daemon, one that keeps its data elsewhere,
//! and one that starts between the question and the removal. Nothing that runs loses its files.
#![cfg(any(target_os = "macos", target_os = "linux"))] // WHY: the engine, the link and the sh script
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/uninstall_world.rs"]
mod world;

use doze_cli::ctx::Process;
use std::path::{Path, PathBuf};
use std::process::Command;
use world::{MAC, NONE, Part, Reap, TERMINAL, World, on_the_sandbox, process, write};

/// An app of the doze home `home`, as the system shows it.
fn app(pid: u32, home: Option<&Path>) -> Process {
    let env = home.map(|h| ("DOZE_HOME".to_owned(), h.display().to_string()));
    Process {
        pid,
        args: vec!["/Applications/Doze.app/Contents/MacOS/doze-app".into()],
        env: env.into_iter().collect(),
    }
}

/// The app holds its lock: it is asked to quit, and never killed. While it stays open its folder and itself stay. macOS asks
/// an app by its name alone, so it is asked only when no other is open and the one that is, is of this home.
#[test]
fn an_open_app_is_asked_to_quit() {
    let elsewhere = Path::new("/w/another/home");
    // (the apps that run, whether it is asked, whether it quits)
    let rows = [
        (vec![app(7, None)], true, true),
        (vec![app(7, None)], true, false),
        (vec![app(7, Some(elsewhere))], false, false),
        (vec![app(7, None), app(8, Some(elsewhere))], false, false),
        (vec![], false, false),
    ];
    for (i, (apps, asks, quits)) in rows.into_iter().enumerate() {
        let mut w = World::new("open", &[Part::App, Part::Files, Part::Data]);
        w.host.processes = apps;
        // Its program is the daemon's too: that is no second app.
        w.host.processes.push(Process {
            args: vec![
                "/A/Doze.app/Contents/MacOS/doze-app".into(),
                "__doze-hand".into(),
            ],
            ..app(9, None)
        });
        let lock = doze_projects::app::lock(&w.sb.home());
        std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
        let held = std::rc::Rc::new(std::cell::RefCell::new(
            doze_os::fs::try_lock(&lock).unwrap(),
        ));
        let asked = std::rc::Rc::new(std::cell::Cell::new(false));
        let (theirs, was_asked) = (held.clone(), asked.clone());
        w.host.programs = Some(Box::new(move |program, args| {
            if program != "osascript" {
                return None;
            }
            assert_eq!(args[1], "tell application id \"dev.doze.app\" to quit");
            was_asked.set(true);
            if quits {
                theirs.borrow_mut().take();
            }
            Some((0, String::new()))
        }));
        if !MAC && quits {
            continue; // nothing asks it there: the person quits it
        }
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(asked.get(), MAC && asks, "row {i}");
        assert_eq!(
            ran.code,
            if quits { 0 } else { 10 },
            "row {i}: {}",
            ran.stderr
        );
        assert_eq!(w.has(Part::App), !quits, "row {i}");
        assert_eq!(w.has(Part::Files), !quits, "row {i}: {}", ran.stderr);
        assert!(w.has(Part::Data));
    }
}

/// The doze.hcl of the project `shop`, whose one app writes its pid in `started` and sleeps, with `more` at its top.
fn shop(w: &World, more: &str) -> PathBuf {
    let config = w.sb.project().join("doze.hcl");
    write(
        &config,
        &format!(
            "stack = \"shop\"\n{more}\ndefaults {{\n  names = false\n}}\n\napp \"api\" {{\n  run = \"echo $$ > {}; exec sleep 600\"\n}}\n",
            w.at("started").display()
        ),
    );
    config
}

/// A project that runs, by the pid of its daemon and of its app.
struct Up {
    daemon: u32,
    api: u32,
    _reap: [Reap; 2],
}

/// Starts it with the real daemon; `data` is the folder its data is in.
fn up(w: &World, data: &Path) -> Up {
    let up = w.doze(NONE, &["up"]);
    assert_eq!(up.code, 0, "{}{}", up.stdout, up.stderr);
    let key = doze_projects::StackKey::new(data);
    let daemon = doze_projects::daemon_pid(&key).unwrap().pid;
    let started = std::fs::read_to_string(w.at("started")).unwrap();
    let api: u32 = started.trim().parse().unwrap();
    let env = doze_os::identity::environment(daemon).unwrap();
    let home = w.sb.home().display().to_string();
    assert!(env.contains(&("DOZE_HOME".into(), home)), "{env:?}");
    Up {
        daemon,
        api,
        _reap: [Reap(daemon), Reap(api)],
    }
}

/// A project that runs, with the real daemon: it is down before anything else goes, its data stands, and one whose daemon
/// was killed has what it left running stopped too.
#[test]
fn a_running_project_is_taken_down_first() {
    for killed in [false, true] {
        let mut w = World::new("up", &[Part::Files, Part::Names]);
        w.with_the_daemon();
        let config = shop(&w, "");
        let key = doze_projects::StackKey::for_config(&w.sb.home(), &config);
        let Up { daemon, api, _reap } = up(&w, key.dir());
        w.host.processes = vec![process(daemon)];
        if killed {
            // Ours by its exact pid.
            let pid = daemon.to_string();
            let kill = Command::new("kill").args(["-9", &pid]).status();
            assert!(kill.unwrap().success());
            while doze_os::process::alive(daemon) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            w.host.processes.clear();
            // Linux ends a daemon's processes with it.
            assert!(!MAC || doze_os::process::alive(api));
            let start = std::time::Instant::now();
            while !MAC && doze_os::process::alive(api) {
                assert!(
                    start.elapsed().as_secs() < 20,
                    "the app outlived its daemon"
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
        // Linux ended the project with its daemon, so nothing of it runs.
        let runs = !killed || MAC;
        for said in ["1 running project", "shop: taken down first"] {
            assert_eq!(
                ran.stdout.contains(said),
                runs,
                "killed {killed}: {}",
                ran.stdout
            );
        }
        assert!(
            (killed && !MAC) || doze_os::process::alive(api),
            "a dry run stops nothing"
        );
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(!doze_os::process::alive(daemon) && !doze_os::process::alive(api));
        assert_eq!(w.left(), []);
        assert!(key.dir().is_dir(), "the project's data stays");
        assert!(config.is_file());
    }
}

/// Finding 3. A project whose doze.hcl keeps its data, or its whole home, elsewhere is taken down like any other, and its
/// folder stays and is named.
#[test]
fn a_running_project_with_its_own_data_dir_is_taken_down() {
    for own_home in [false, true] {
        let mut w = World::new("dd", &[Part::Files, Part::Program]);
        w.with_the_daemon();
        let data = w.at("dd");
        let more = if own_home {
            write(&w.at("home2/shared/names-off"), "");
            format!(
                "home = \"{0}\"\ndata_dir = \"{1}\"\n",
                w.at("home2").display(),
                data.display()
            )
        } else {
            // As a person writes it: from the folder of the file.
            "data_dir = \"../dd\"\n".to_owned()
        };
        shop(&w, &more);
        let Up { daemon, api, _reap } = up(&w, &data);
        w.host.processes = vec![process(daemon)];
        let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
        let of = format!(
            "shop (of the doze home {}): taken down",
            w.at("home2").display()
        );
        for said in [
            if own_home {
                &of
            } else {
                "shop: taken down first"
            },
            "shop's data",
            &data.display().to_string(),
        ] {
            assert!(ran.stdout.contains(said), "{said}: {}", ran.stdout);
        }
        assert!(doze_os::process::alive(daemon));
        // Another doze home than the one it is of leaves it alone.
        let mine = w.host.person_home.replace(w.at("me/.doze"));
        if own_home {
            let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
            assert!(!ran.stdout.contains("shop"), "{}", ran.stdout);
        }
        w.host.person_home = mine;
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(!doze_os::process::alive(daemon) && !doze_os::process::alive(api));
        assert!(data.join("project.json").is_file(), "its data stays");
        assert!(ran.stdout.contains(&data.display().to_string()));
        assert_eq!(w.left(), []);
    }
}

/// One that keeps its data inside doze's own folder is taken down, and the data stays all the same: it is said once.
#[test]
fn a_running_project_with_its_data_in_dozes_folder_keeps_it() {
    let mut w = World::new("in", &[Part::Files, Part::Program]);
    w.with_the_daemon();
    let data = w.at("home/kept");
    shop(&w, "data_dir = \"../home/kept\"\n");
    let Up { daemon, _reap, .. } = up(&w, &data);
    w.host.processes = vec![process(daemon)];
    let line = format!("{} (", data.display());
    let dry = w.doze(NONE, &["uninstall", "--dry-run", "--delete-data"]);
    assert_eq!(dry.stdout.matches(&line).count(), 1, "{}", dry.stdout);
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!doze_os::process::alive(daemon));
    assert!(data.join("project.json").is_file(), "{}", ran.stdout);
    assert!(ran.stdout.contains(&line), "{}", ran.stdout);
    assert_eq!(w.left(), []);
}

/// Finding 3. A daemon that cannot be told, for its file changed since it started, is named, and nothing is done beside it.
#[test]
fn a_daemon_that_cannot_be_told_stops_the_uninstall() {
    let mut w = World::new("odd", &[Part::Files, Part::Program]);
    w.with_the_daemon();
    let config = shop(&w, "data_dir = \"../dd\"\n");
    let Up { daemon, _reap, .. } = up(&w, &w.at("dd"));
    w.host.processes = vec![process(daemon)];
    shop(&w, "data_dir = \"../moved\"\n");
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    for said in [
        &config.display().to_string(),
        &format!("pid {daemon}"),
        "nothing was changed",
        "back as it was when the project started and run doze down",
        &format!("or end it: kill {daemon}"),
    ] {
        assert!(ran.stderr.contains(said), "{said}: {}", ran.stderr);
    }
    assert_eq!(w.left(), [Part::Files, Part::Program]);
    assert!(doze_os::process::alive(daemon));
    let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
    assert!(ran.stdout.contains("Yours to do\n  put "), "{}", ran.stdout);
}

/// A project of another doze home, where `DOZE_HOME` put it and not its doze.hcl, is said to be of that home.
#[test]
fn a_project_of_another_doze_home_is_said_to_be_of_it() {
    let mut other = World::new("theirs", &[]);
    other.with_the_daemon();
    let config = shop(&other, "");
    let key = doze_projects::StackKey::for_config(&other.sb.home(), &config);
    let Up { daemon, _reap, .. } = up(&other, key.dir());
    let mut w = World::new("mine", &[Part::Files]);
    w.host.processes = vec![process(daemon)];
    let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
    let home = other.sb.home().display().to_string();
    for said in [
        &format!("shop (of the doze home {home}): taken down first"),
        &format!("; of the doze home {home})"),
    ] {
        assert!(ran.stdout.contains(said), "{said}: {}", ran.stdout);
    }
    assert!(
        !ran.stdout.contains("its doze.hcl keeps it there"),
        "{}",
        ran.stdout
    );
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!doze_os::process::alive(daemon) && key.dir().is_dir());
}

/// Finding 3. What holds a name in the home's registry runs too, though no process was found for it.
#[test]
fn a_project_that_only_the_registry_knows_stops_the_uninstall() {
    let mut w = World::new("reg", &[Part::Files]);
    w.with_the_daemon();
    shop(&w, "data_dir = \"../dd\"\n");
    let Up { daemon, _reap, .. } = up(&w, &w.at("dd"));
    let names = serde_json::json!({
        "_format": {"ip": "", "pid": 0, "owner": "doze", "tier": "", "format": 2},
        "api.shop.doze": {"ip": "127.0.0.9", "pid": daemon, "owner": "doze", "tier": "app"},
    });
    write(&w.sb.home().join("names.json"), &names.to_string());
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    assert!(
        ran.stderr.contains("serves api.shop.doze runs"),
        "{}",
        ran.stderr
    );
    assert!(w.has(Part::Files));
}

/// Point 6. A registry of names that does not parse, or that a newer doze wrote, does not say that nobody holds a name.
#[test]
fn a_registry_that_does_not_say_is_not_nobody() {
    let newer =
        r#"{"_format": {"ip": "", "pid": 0, "format": 99}, "a.doze": {"ip": "", "pid": 1}}"#;
    for (text, why) in [
        ("{ garbage", "it does not read as doze's"),
        ("[]", "it does not read as doze's"),
        (newer, "a newer doze wrote it"),
    ] {
        let w = World::new("unsaid", &[Part::Files]);
        write(&w.sb.home().join("names.json"), text);
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(ran.code, 10, "{text}: {}", ran.stderr);
        for said in ["whether a project holds a name cannot be told", why] {
            assert!(ran.stderr.contains(said), "{text}: {}", ran.stderr);
        }
        assert!(w.has(Part::Files), "{text}");
    }
}

/// A daemon that starts for the project `late-1`: its files, and its lock, held for as long as what is given back lives.
fn late(home: &Path) -> std::fs::File {
    let dir = home.join("projects/late-1");
    write(&dir.join("clusters/db/base"), "live");
    write(&dir.join("run/doze.daemon.lock"), "");
    let lock = dir.join("run/doze.daemon.lock");
    let lock = std::fs::File::options().write(true).open(lock).unwrap();
    lock.lock().unwrap();
    lock
}

/// Finding 2. A project that starts while the password waits keeps its files, all of the home's with them, and is named.
#[test]
fn what_starts_while_the_password_waits_keeps_its_files() {
    for app in [false, true] {
        let mut w = World::new(
            "late",
            &[
                Part::Engine,
                Part::Names,
                Part::Files,
                Part::Data,
                Part::Program,
            ],
        );
        let (root, home) = (w.sb.root.clone(), w.sb.home());
        let held = std::rc::Rc::new(std::cell::RefCell::new(Vec::<Box<dyn std::any::Any>>::new()));
        let theirs = held.clone();
        w.host.root = Some(Box::new(move |plan| {
            theirs.borrow_mut().push(if app {
                let lock = doze_projects::app::lock(&home);
                std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
                Box::new(doze_os::fs::try_lock(&lock).unwrap().unwrap())
            } else {
                Box::new(late(&home))
            });
            on_the_sandbox(&root, plan)
        }));
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 10, "{}", ran.stderr);
        let who = if app { "the Doze app" } else { "late-1" };
        let said = format!("is still in use: {who}");
        assert!(ran.stderr.contains(&said), "{}", ran.stderr);
        // The project's containers run in the engine.
        let kept = [Part::Engine, Part::Files, Part::Data, Part::Program];
        assert_eq!(w.left(), kept, "{}", ran.stderr);
        let live = w.sb.home().join("projects/late-1/clusters/db/base");
        assert_eq!(live.is_file(), !app);
        held.borrow_mut().clear();
        let root = w.sb.root.clone();
        w.host.root = Some(Box::new(move |plan| on_the_sandbox(&root, plan)));
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert_eq!(w.left(), []);
    }
}

/// Finding 2. One that starts, and is over again, while the password waits was never in the list: its data stays.
#[test]
fn data_that_is_new_since_the_yes_stays() {
    let mut w = World::new("new", &[Part::Names, Part::Files, Part::Data]);
    let (root, home) = (w.sb.root.clone(), w.sb.home());
    w.host.root = Some(Box::new(move |plan| {
        drop(late(&home));
        write(&home.join("letter.txt"), "mine");
        on_the_sandbox(&root, plan)
    }));
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    for at in ["projects/late-1/clusters/db/base", "letter.txt"] {
        assert!(w.sb.home().join(at).is_file(), "{at}");
    }
    assert!(!w.has(Part::Data) && ran.stderr.contains("is new since you were asked"));
}

/// Finding 2. One that starts while the question waits: nothing at all is changed.
#[test]
fn what_starts_while_the_question_waits_stops_the_uninstall() {
    let mut w = World::new("asked", &[Part::Names, Part::Files, Part::Data]);
    let home = w.sb.home();
    let held = std::rc::Rc::new(std::cell::RefCell::new(None));
    let theirs = held.clone();
    w.host.at_question = Some(Box::new(move || {
        theirs.borrow_mut().get_or_insert_with(|| late(&home));
    }));
    w.types(&["y", "delete"]);
    let ran = w.doze(TERMINAL, &["uninstall"]);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    for said in ["late-1 started since you were asked", "still in use"] {
        assert!(ran.stderr.contains(said), "{said}: {}", ran.stderr);
    }
    assert_eq!(w.left(), [Part::Names, Part::Files, Part::Data]);
    assert_eq!(w.prompts(), 0);
}

/// An engine that somebody started by hand has no job in launchd: it is seen all the same, is never taken for one that is
/// not there, and keeps its files until it is stopped.
#[test]
fn an_engine_started_by_hand_is_seen_and_kept() {
    if !MAC {
        return; // a package's service or nothing
    }
    let w = World::new("hand", &[Part::Files]);
    let image = w.sb.home().join("containers/data/disk.img");
    write(&image, "image");
    // What its daemon holds for as long as it runs.
    write(&w.at("run/daemon.lock"), "");
    let lock = std::fs::File::options()
        .write(true)
        .open(w.at("run/daemon.lock"))
        .unwrap();
    lock.lock().unwrap();
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    for said in ["started by hand", "doze containers engine stop"] {
        assert!(ran.stderr.contains(said), "{said}: {}", ran.stderr);
    }
    assert!(image.is_file());
    // Closed alone, it is held on by any program that another test starts at this moment.
    lock.unlock().unwrap();
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!image.exists());
}

/// The link on the `PATH` is what finishes an uninstall in a terminal: while a step before it failed it stays, though what
/// root does went well.
#[test]
fn the_link_stays_after_a_step_that_failed() {
    let w = World::new("link", &[Part::Names, Part::Link, Part::Program]);
    let lock = doze_projects::app::lock(&w.sb.home());
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let held = doze_os::fs::try_lock(&lock).unwrap().unwrap();
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    assert_eq!(w.left(), [Part::Link, Part::Program], "{}", ran.stderr);
    drop(held);
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(w.left(), []);
}
