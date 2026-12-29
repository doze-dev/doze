//! `doze update`'s hand-over, for real: `up` starts the built doze as the stack's daemon, `update` (brew faked by the
//! test host, the new doze the built one on the PATH) stops that daemon, starts a new one from the doze on the PATH with
//! the recorded doze.hcl, and wakes the app again. `down` then stops the new one.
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

/// Stops a daemon the test started (by its exact pid, while it lives) however the test ends.
struct Reap(Vec<u32>);

impl Drop for Reap {
    fn drop(&mut self) {
        for pid in self
            .0
            .iter()
            .copied()
            .filter(|p| doze_os::process::alive(*p))
        {
            let _ = doze_os::process::terminate(pid);
        }
    }
}

#[test]
fn update_moves_a_running_stack_to_the_new_doze_and_wakes_what_was_awake() {
    if !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["registry".to_owned(), "project bare".to_owned()]);
    let built = sb.program();
    host.daemon_exe = Some(built.clone());
    let bin = sb.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    doze_os::fs::write_script(&bin.join("brew"), "#!/bin/sh\n").unwrap();
    std::os::unix::fs::symlink(&built, bin.join("doze")).unwrap();
    host.env.insert("PATH".into(), bin.display().to_string());
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let old = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let mut reap = Reap(old.into_iter().collect());
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    let upd = fixture::run(
        &sb,
        &host,
        Terminals::default(),
        true,
        &["--json", "update"],
    );
    let new = doze_projects::daemon_pid(&key).map(|p| p.pid);
    reap.0.extend(new);
    assert_eq!(upd.code, 0, "{}\n{}", upd.stdout, upd.stderr);
    let v: serde_json::Value = serde_json::from_str(&upd.stdout).unwrap();
    let moved = &v["data"]["stacks"][0];
    assert_eq!(moved["stack"], "shop", "{}", upd.stdout);
    assert_eq!(moved["moved"], true, "{}", upd.stdout);
    assert_eq!(moved["detail"], "woken again: web", "{}", upd.stdout);
    assert!(
        old.is_some_and(|p| !doze_os::process::alive(p)),
        "the old daemon is gone"
    );
    assert!(
        new.is_some_and(doze_os::process::alive) && new != old,
        "a new daemon runs"
    );
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
}

/// A stack whose daemon cannot be identified (its pid file names none) keeps the old doze, named with why: exit 11.
#[test]
fn a_stack_that_cannot_be_moved_is_named_and_the_update_is_partial() {
    if !setup::sockets() {
        return;
    }
    let (sb, mut host, _d) = setup::prepare(&[
        "registry".to_owned(),
        "project bare".to_owned(),
        "daemon empty".to_owned(),
    ]);
    let bin = sb.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    doze_os::fs::write_script(&bin.join("brew"), "#!/bin/sh\n").unwrap();
    host.env.insert("PATH".into(), bin.display().to_string());
    host.daemon_exe = Some(sb.program());
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let config = sb.project().join("doze.hcl");
    // Should a daemon start after all, it is of this home.
    let stack = std::fs::read_to_string(&config).unwrap();
    let home = format!("home = \"{}\"\n{stack}", sb.home().display());
    std::fs::write(&config, home).unwrap();
    let config = config.display().to_string();
    doze_projects::update(key.dir(), |p| p.config = config).unwrap();
    let upd = fixture::run(&sb, &host, Terminals::default(), true, &["update"]);
    assert_eq!(upd.code, 11, "{}\n{}", upd.stdout, upd.stderr);
    assert!(
        upd.stderr.contains("1 stack(s) keep doze"),
        "{}",
        upd.stderr
    );
    assert!(
        upd.stderr.contains("its pid file names no daemon"),
        "{}",
        upd.stderr
    );
}

/// A stack with a database in the middle of its first start stays where it is: moving it would cut that.
#[test]
fn a_first_start_is_not_cut_by_an_update() {
    if !setup::sockets() {
        return;
    }
    let lines = ["registry", "project bare", "daemon first-start-at-work"].map(str::to_owned);
    let (sb, mut host, _d) = setup::prepare(&lines);
    let bin = sb.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    doze_os::fs::write_script(&bin.join("brew"), "#!/bin/sh\n").unwrap();
    host.env.insert("PATH".into(), bin.display().to_string());
    host.daemon_exe = Some(sb.program());
    let config = sb.project().join("doze.hcl");
    let key = doze_projects::StackKey::for_config(&sb.home(), &config);
    let config = config.display().to_string();
    doze_projects::update(key.dir(), |p| p.config = config).unwrap();
    let upd = fixture::run(&sb, &host, Terminals::default(), true, &["update"]);
    assert_eq!(upd.code, 11, "{}\n{}", upd.stdout, upd.stderr);
    for it in [
        "would cut the first start of db (nothing listens on its port 5432 yet)",
        "doze up in each one, when its first start is over",
    ] {
        assert!(upd.stderr.contains(it), "{it}: {}", upd.stderr);
    }
}

/// A new doze that does not run stops nothing: every stack stays on the old one, named, exit 11.
#[test]
fn a_new_doze_that_does_not_run_stops_nothing() {
    if !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["registry".to_owned(), "project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let bin = sb.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for (name, body) in [("brew", "#!/bin/sh\n"), ("doze", "#!/bin/sh\nexit 1\n")] {
        doze_os::fs::write_script(&bin.join(name), body).unwrap();
    }
    host.env.insert("PATH".into(), bin.display().to_string());
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let old = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let _reap = Reap(old.into_iter().collect());
    assert_eq!(up.code, 0, "{}", up.stderr);
    let upd = fixture::run(&sb, &host, Terminals::default(), true, &["update"]);
    assert_eq!(upd.code, 11, "{}\n{}", upd.stdout, upd.stderr);
    assert!(
        upd.stderr.contains("does not run as this doze")
            && upd.stderr.contains("nothing was stopped"),
        "{}",
        upd.stderr
    );
    assert!(
        old.is_some_and(doze_os::process::alive),
        "the old daemon was stopped"
    );
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
}

/// An older doze on the PATH (one that runs `version` but cannot answer `--json version`, as the Go doze) is never
/// handed a stack: nothing is stopped, exit 11.
#[test]
fn an_older_doze_on_the_path_is_never_handed_a_stack() {
    if !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["registry".to_owned(), "project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let bin = sb.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for (name, body) in [
        ("brew", "#!/bin/sh\n"),
        (
            "doze",
            "#!/bin/sh\n[ \"$1\" = --json ] && { echo 'Error: unknown flag: --json' >&2; exit 1; }\necho 'doze 0.1.1'\n",
        ),
    ] {
        doze_os::fs::write_script(&bin.join(name), body).unwrap();
    }
    host.env.insert("PATH".into(), bin.display().to_string());
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let old = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let _reap = Reap(old.into_iter().collect());
    assert_eq!(up.code, 0, "{}", up.stderr);
    let upd = fixture::run(&sb, &host, Terminals::default(), true, &["update"]);
    assert_eq!(upd.code, 11, "{}\n{}", upd.stdout, upd.stderr);
    assert!(
        upd.stderr.contains("does not run as this doze")
            && upd.stderr.contains("nothing was stopped"),
        "{}",
        upd.stderr
    );
    assert!(
        old.is_some_and(doze_os::process::alive),
        "the old daemon was stopped"
    );
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
}

/// #186: a stack an older doze runs from a folder named the old way (here the symlinked spelling's lexical slug) is
/// moved to its new folder during the hand-over, stopped and under its lock, and the new daemon starts there.
#[test]
fn update_adopts_a_legacy_folder_and_the_new_daemon_is_found() {
    if !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["registry".to_owned(), "project bare".to_owned()]);
    new_doze_on_path(&sb, &mut host);
    let link = sb.root.join("link");
    std::os::unix::fs::symlink(sb.project(), &link).unwrap();
    let linked = link.join("doze.hcl");
    let legacy = doze_projects::legacy::legacy_slugs(&linked);
    assert_eq!(legacy.len(), 1, "{legacy:?}");
    let old_key = doze_projects::StackKey::new(sb.home().join("projects").join(&legacy[0]));
    let new_key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let body = "app \"web\" {\n  run = \"exec sleep 600\"\n}\n";
    // The older doze's layout: the daemon runs from the legacy folder (a data_dir stands in for the old slug).
    let hcl = |data_dir: &str| {
        format!(
            "stack = \"shop\"\nhome = \"{}\"\n{data_dir}\n{body}",
            sb.home().display()
        )
    };
    let pinned = format!("data_dir = \"{}\"", old_key.dir().display());
    std::fs::write(sb.project().join("doze.hcl"), hcl(&pinned)).unwrap();
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let old = doze_projects::daemon_pid(&old_key).map(|p| p.pid);
    let mut reap = Reap(old.into_iter().collect());
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    let config = linked.display().to_string();
    doze_projects::update(old_key.dir(), |p| p.config = config).unwrap();
    std::fs::write(sb.project().join("doze.hcl"), hcl("")).unwrap();
    let upd = fixture::run(
        &sb,
        &host,
        Terminals::default(),
        true,
        &["--json", "update"],
    );
    let new = doze_projects::daemon_pid(&new_key).map(|p| p.pid);
    reap.0.extend(new);
    assert_eq!(upd.code, 0, "{}\n{}", upd.stdout, upd.stderr);
    let v: serde_json::Value = serde_json::from_str(&upd.stdout).unwrap();
    let moved = &v["data"]["stacks"][0];
    assert_eq!(moved["moved"], true, "{}", upd.stdout);
    assert_eq!(moved["detail"], "woken again: web", "{}", upd.stdout);
    assert!(!old_key.dir().exists(), "the legacy folder was moved");
    assert!(new_key.record().exists(), "its record came along");
    assert!(
        new.is_some_and(doze_os::process::alive) && new != old,
        "the new daemon runs from the new folder"
    );
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
}

/// One that may be another folder's, by its record, is left running: nothing starts empty beside it, and nobody was asked.
#[test]
fn update_leaves_a_stack_running_whose_old_folder_may_be_anothers() {
    if !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["registry".to_owned(), "project bare".to_owned()]);
    new_doze_on_path(&sb, &mut host);
    let link = sb.root.join("link");
    std::os::unix::fs::symlink(sb.project(), &link).unwrap();
    let linked = link.join("doze.hcl");
    let legacy = doze_projects::legacy::legacy_slugs(&linked);
    assert_eq!(legacy.len(), 1, "{legacy:?}");
    let old_key = doze_projects::StackKey::new(sb.home().join("projects").join(&legacy[0]));
    let new_key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let body = "app \"web\" {\n  run = \"exec sleep 600\"\n}\n";
    // The older doze's layout: the daemon runs from the legacy folder (a data_dir stands in for the old slug).
    let hcl = |data_dir: &str| {
        format!(
            "stack = \"shop\"\nhome = \"{}\"\n{data_dir}\n{body}",
            sb.home().display()
        )
    };
    let pinned = format!("data_dir = \"{}\"", old_key.dir().display());
    std::fs::write(sb.project().join("doze.hcl"), hcl(&pinned)).unwrap();
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let old = doze_projects::daemon_pid(&old_key).map(|p| p.pid);
    let mut reap = Reap(old.into_iter().collect());
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    let config = linked.display().to_string();
    doze_projects::update(old_key.dir(), |p| {
        p.config = config;
        p.extra.clear();
    })
    .unwrap();
    let kept = "clusters/web/mine";
    std::fs::create_dir_all(old_key.dir().join("clusters/web")).unwrap();
    std::fs::write(old_key.dir().join(kept), "kept").unwrap();
    std::fs::write(sb.project().join("doze.hcl"), hcl("")).unwrap();
    let upd = fixture::run(
        &sb,
        &host,
        Terminals::default(),
        true,
        &["--json", "update"],
    );
    assert!(upd.stdout.contains("left running"), "{}", upd.stdout);
    assert!(upd.stdout.contains("doze up --take-data"), "{}", upd.stdout);
    assert_eq!(doze_projects::daemon_pid(&old_key).map(|p| p.pid), old);
    assert!(old.is_some_and(doze_os::process::alive));
    assert!(!new_key.dir().exists(), "nothing started beside it");
    // What it says to do.
    let take = ["-c", linked.to_str().unwrap(), "up", "--take-data"];
    let take = fixture::run(&sb, &host, Terminals::default(), false, &take);
    reap.0
        .extend(doze_projects::daemon_pid(&new_key).map(|p| p.pid));
    assert_eq!(take.code, 0, "{}", take.stderr);
    assert!(!old_key.dir().exists() && new_key.dir().join(kept).exists());
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
}

/// As the engine writes one down.
fn record_of(pid: u32) -> String {
    let mark = doze_os::identity::mark(pid).unwrap();
    format!("{pid}\n1\nterm 8000\nmark {mark}\n")
}

/// #186: a legacy folder that is this project's but still held (here an engine pid it recorded is alive) is not
/// moved, and the stack is left stopped with what holds it: never started in an empty folder beside its state.
#[test]
fn update_leaves_a_held_legacy_stack_stopped_and_says_why() {
    if !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["registry".to_owned(), "project bare".to_owned()]);
    new_doze_on_path(&sb, &mut host);
    let link = sb.root.join("link");
    std::os::unix::fs::symlink(sb.project(), &link).unwrap();
    let linked = link.join("doze.hcl");
    let legacy = doze_projects::legacy::legacy_slugs(&linked);
    let old_key = doze_projects::StackKey::new(sb.home().join("projects").join(&legacy[0]));
    let new_key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let body = "app \"web\" {\n  run = \"exec sleep 600\"\n}\n";
    let hcl = |data_dir: &str| {
        format!(
            "stack = \"shop\"\nhome = \"{}\"\n{data_dir}\n{body}",
            sb.home().display()
        )
    };
    let pinned = format!("data_dir = \"{}\"", old_key.dir().display());
    std::fs::write(sb.project().join("doze.hcl"), hcl(&pinned)).unwrap();
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    let old = doze_projects::daemon_pid(&old_key).map(|p| p.pid);
    let mut reap = Reap(old.into_iter().collect());
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    let config = linked.display().to_string();
    doze_projects::update(old_key.dir(), |p| p.config = config).unwrap();
    std::fs::write(sb.project().join("doze.hcl"), hcl("")).unwrap();
    // An engine the old daemon left running from its folder (a crash would leave one like it).
    let mut engine = std::process::Command::new("sleep")
        .arg("120")
        .spawn()
        .unwrap();
    reap.0.push(engine.id());
    std::fs::write(
        old_key.run_dir().join("backend-left.pid"),
        record_of(engine.id()),
    )
    .unwrap();
    let upd = fixture::run(
        &sb,
        &host,
        Terminals::default(),
        true,
        &["--json", "update"],
    );
    let v: serde_json::Value = serde_json::from_str(&upd.stdout).unwrap();
    let moved = &v["data"]["stacks"][0];
    assert_eq!(moved["moved"], false, "{}", upd.stdout);
    let detail = moved["detail"].as_str().unwrap_or_default();
    assert!(
        detail.contains("not started again")
            && detail.contains(&format!("process {}", engine.id()))
            && detail.contains("doze up"),
        "{detail}"
    );
    assert!(
        old.is_some_and(|p| !doze_os::process::alive(p)),
        "the old daemon was stopped"
    );
    assert!(
        old_key.dir().join("project.json").exists(),
        "its state stays where it is"
    );
    assert!(
        !new_key.dir().exists(),
        "nothing was started in a new folder"
    );
    let _ = engine.kill();
    let _ = engine.wait();
}

/// The built doze as the daemon and as the `doze` on the PATH (the new one `update` hands over to), brew faked.
fn new_doze_on_path(sb: &fixture::Sandbox, host: &mut fixture::FakeHost) {
    let built = sb.program();
    host.daemon_exe = Some(built.clone());
    let bin = sb.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    doze_os::fs::write_script(&bin.join("brew"), "#!/bin/sh\n").unwrap();
    std::os::unix::fs::symlink(&built, bin.join("doze")).unwrap();
    host.env.insert("PATH".into(), bin.display().to_string());
}

/// A doze.hcl the new doze does not accept: its stack is not stopped, and the reason is the new doze's own.
struct Refused {
    /// What was written over the doze.hcl the daemon started with.
    hcl: &'static str,
    /// What of the new doze's words must be in the answer.
    said: &'static [&'static str],
}

/// `shop` is started, its doze.hcl becomes `case`'s, and `update` runs with a second stack, `other`, up beside it:
/// `shop` runs on as it was, named with why (exit 11), and `other` is moved.
fn keeps_the_stack_it_cannot_start(case: &Refused) {
    if !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["registry".to_owned(), "project bare".to_owned()]);
    new_doze_on_path(&sb, &mut host);
    let run = |args: &[&str]| fixture::run(&sb, &host, Terminals::default(), true, args);
    let head = |stack: &str| {
        format!(
            "stack = \"{stack}\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n",
            sb.home().display()
        )
    };
    let shop = sb.project().join("doze.hcl");
    let other = sb.root.join("other").join("doze.hcl");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(&shop, head("shop")).unwrap();
    std::fs::write(&other, head("other")).unwrap();
    let pid = |config: &std::path::Path| {
        let key = doze_projects::StackKey::for_config(&sb.home(), config);
        doze_projects::daemon_pid(&key).map(|p| p.pid)
    };
    let mut reap = Reap(Vec::new());
    for config in [&shop, &other] {
        let up = run(&["-c", config.to_str().unwrap(), "up"]);
        reap.0.extend(pid(config));
        assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    }
    let (shop_was, other_was) = (pid(&shop).unwrap(), pid(&other).unwrap());

    std::fs::write(&shop, format!("{}{}", head("shop"), case.hcl)).unwrap();
    let upd = run(&["--json", "update"]);
    reap.0.extend(pid(&other));
    reap.0.extend(pid(&shop));

    assert!(
        doze_os::process::alive(shop_was) && pid(&shop) == Some(shop_was),
        "the old daemon was stopped: {}",
        upd.stdout
    );
    let key = doze_projects::StackKey::for_config(&sb.home(), &shop);
    let snap = doze_control::Client::socket(key.socket())
        .dial()
        .and_then(|c| c.snapshot())
        .unwrap();
    assert_eq!(snap.instances[0].name, "web");
    assert_eq!(snap.instances[0].state, "active", "its app was stopped");
    assert_eq!(upd.code, 11, "{}\n{}", upd.stdout, upd.stderr);
    let v: serde_json::Value = serde_json::from_str(&upd.stdout).unwrap();
    let stacks = v["data"]["stacks"].as_array().unwrap();
    let of = |name: &str| stacks.iter().find(|m| m["stack"] == name).unwrap();
    assert_eq!(of("shop")["moved"], false, "{}", upd.stdout);
    let detail = of("shop")["detail"].as_str().unwrap();
    for words in case.said {
        assert!(detail.contains(words), "{words:?} in {detail}");
    }
    assert_eq!(of("other")["moved"], true, "{}", upd.stdout);
    assert!(!doze_os::process::alive(other_was) && pid(&other).is_some());

    for config in [&shop, &other] {
        // `down` goes on when the file does not load.
        let down = run(&["-c", config.to_str().unwrap(), "down"]);
        assert_eq!(down.code, 0, "{}", down.stderr);
    }
}

#[test]
fn a_stack_with_a_shared_name_and_nothing_shared_stays_on_the_old_doze() {
    keeps_the_stack_it_cannot_start(&Refused {
        hcl: "\ncontainer \"db\" {\n  image = \"postgres:18\"\n  port = 5432\n  shared_name = \"db\"\n}\n",
        said: &[
            "the new doze does not start this stack's doze.hcl",
            "shared_name names a shared container, and this one is not shared",
            "nothing was stopped",
        ],
    });
}

#[test]
fn a_stack_whose_file_no_longer_parses_stays_on_the_old_doze() {
    keeps_the_stack_it_cannot_start(&Refused {
        hcl: "\napp \"api\" {\n",
        said: &[
            "the new doze does not start this stack's doze.hcl",
            "doze.hcl:",
            "nothing was stopped",
        ],
    });
}

/// What only the whole load finds, not the shape `doze up` reads first: two blocks on one port.
#[test]
fn a_stack_the_whole_load_refuses_stays_on_the_old_doze() {
    keeps_the_stack_it_cannot_start(&Refused {
        hcl: "\napp \"a\" {\n  run  = \"true\"\n  port = 7711\n}\napp \"b\" {\n  run  = \"true\"\n  port = 7711\n}\ndefaults {\n  names = false\n}\n",
        said: &["port conflict", "nothing was stopped"],
    });
}

/// A stack started with a `--var` that has no default: the new daemon would not have it (the hand-over cannot know
/// it), so the file does not load for the new doze, and the stack runs on with the value it was started with.
#[test]
fn a_stack_started_with_a_var_that_has_no_default_stays_on_the_old_doze() {
    if !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["registry".to_owned(), "project bare".to_owned()]);
    new_doze_on_path(&sb, &mut host);
    let config = sb.project().join("doze.hcl");
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\nvariable \"secs\" {{}}\n\napp \"web\" {{\n  run = \"exec sleep ${{var.secs}}\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(&config, hcl).unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &config);
    let run = |args: &[&str]| fixture::run(&sb, &host, Terminals::default(), true, args);
    let up = run(&["--var", "secs=600", "up"]);
    let old = doze_projects::daemon_pid(&key).map(|p| p.pid);
    let mut reap = Reap(old.into_iter().collect());
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);

    let upd = run(&["--json", "update"]);
    let now = doze_projects::daemon_pid(&key).map(|p| p.pid);
    reap.0.extend(now);
    assert_eq!(upd.code, 11, "{}\n{}", upd.stdout, upd.stderr);
    assert!(old.is_some_and(doze_os::process::alive) && now == old);
    let v: serde_json::Value = serde_json::from_str(&upd.stdout).unwrap();
    let moved = &v["data"]["stacks"][0];
    assert_eq!(moved["moved"], false, "{}", upd.stdout);
    let detail = moved["detail"].as_str().unwrap();
    for words in ["secs", "nothing was stopped"] {
        assert!(detail.contains(words), "{words:?} in {detail}");
    }
    let down = run(&["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
}
