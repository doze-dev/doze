//! What comes to life at each moment of `doze uninstall` after the yes: every look before something goes is there for one of
//! these, and each test fails without its own.
#![cfg(any(target_os = "macos", target_os = "linux"))] // WHY: the engine, the link and the sh script
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/uninstall_world.rs"]
mod world;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use world::{MAC, NONE, Part, TERMINAL, World, on_the_sandbox, write};

const DELETE: [&str; 3] = ["--yes", "uninstall", "--delete-data"];

/// What was started, until the test ends.
type Held = Rc<RefCell<Vec<Box<dyn Any>>>>;

/// The app of `home` opens: it holds its lock.
fn app_opens(home: &Path) -> Box<dyn Any> {
    let lock = doze_projects::app::lock(home);
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    Box::new(doze_os::fs::try_lock(&lock).unwrap().unwrap())
}

/// The project `late` of `home` starts: its daemon holds its lock.
fn project_starts(home: &Path) -> Box<dyn Any> {
    let dir = home.join("projects/late-1");
    write(&dir.join("clusters/db/base"), "live");
    Box::new(
        doze_os::fs::try_lock(&made(dir.join("run/doze.daemon.lock")))
            .unwrap()
            .unwrap(),
    )
}

fn made(at: PathBuf) -> PathBuf {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    at
}

/// How often a whole uninstall of the computer `new` asks the host for `what`.
fn times(new: impl Fn() -> World, what: &'static str) -> usize {
    let mut w = new();
    let n = Rc::new(Cell::new(0));
    let count = n.clone();
    w.host.at_asked = Some(Box::new(move |asked| {
        count.set(count.get() + usize::from(asked == what));
    }));
    let ran = w.doze(NONE, &DELETE);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    n.get()
}

/// `happens` in the computer `w` the `nth` time that the host is asked for `what`.
fn at(w: &mut World, (what, nth): (&'static str, usize), happens: impl Fn() + 'static) {
    let n = Cell::new(0);
    w.host.at_asked = Some(Box::new(move |asked| {
        n.set(n.get() + usize::from(asked == what));
        if asked == what && n.get() == nth {
            happens();
        }
    }));
}

/// What was not in the list, or was said to stay, and would go by the time of the yes: nothing at all is changed. The next run
/// shows it, and takes it.
#[test]
fn what_the_list_did_not_show_stops_all_of_it() {
    let engine = if MAC {
        ".doze/containers/engine"
    } else {
        "system/package"
    };
    let names = if MAC { "system/Library" } else { "system/etc" };
    let mut rows = vec![
        ("system/var/run/docker.sock", "doze as Docker's default"),
        (engine, "the container engine"),
        ("me/.docker/contexts", "the Docker context"),
        ("me/.docker/config.json", "the Docker context"),
        ("Applications/Doze.app", "the Doze app"),
        ("me/.local/bin/doze", "doze"),
        ("login", "the start at login"),
        (names, "the .doze names"),
    ];
    if !MAC {
        rows.push((
            "system/var/lib/doze-containers",
            "images, volumes and containers",
        ));
    }
    for (what, said) in rows {
        let mut w = World::new("shown", &world::PARTS);
        write(
            &w.at("system/var/lib/doze-containers/images/layer"),
            "image",
        );
        let at = match what {
            "login" => doze_os::autostart::path_in(&w.at("me"), None).unwrap(),
            engine if engine.starts_with(".doze/") => {
                w.sb.root.join(engine.replace(".doze", "home"))
            }
            other => w.at(other),
        };
        let away = w.at("away");
        // Docker uses the context: then it stays, until docker uses another.
        let used = what.ends_with("config.json");
        match used {
            true => write(&at, r#"{"currentContext": "doze"}"#),
            false => std::fs::rename(&at, &away).unwrap(),
        }
        // Of the data the second question shows it, so it comes while that waits.
        let nth = Cell::new(if what.ends_with("lib/doze-containers") {
            2
        } else {
            1
        });
        w.host.at_question = Some(Box::new(move || {
            nth.set(nth.get() - 1);
            match (nth.get(), used) {
                (0, true) => write(&at, "{}"),
                (0, false) => std::fs::rename(&away, &at).unwrap(),
                _ => {}
            }
        }));
        w.types(&["y", "delete"]);
        let ran = w.doze(TERMINAL, &["uninstall"]);
        assert_eq!(ran.code, 10, "{what}: {}", ran.stderr);
        for said in [said, "was not in the list: nothing was changed"] {
            assert!(ran.stderr.contains(said), "{what}: {said}: {}", ran.stderr);
        }
        assert_eq!(w.left(), world::PARTS, "{what}");
        assert_eq!(w.prompts(), 0, "{what}");
        w.host.at_question = None;
        let ran = w.doze(NONE, &DELETE);
        assert_eq!(ran.code, 0, "{what}: {}", ran.stderr);
        assert_eq!(w.left(), [], "{what}");
    }
}

/// A Doze.app and a program that come after the yes stay.
#[test]
fn a_program_that_comes_after_the_yes_stays() {
    let new = || World::new("comes", &[Part::Files, Part::Program]);
    let looks = times(new, "processes");
    let mut w = new();
    let app = w.at("Applications/Doze.app/Contents");
    at(&mut w, ("processes", looks - 1), move || {
        write(&app.join("MacOS/doze-app"), "");
        let id = "<dict><key>CFBundleIdentifier</key><string>dev.doze.app</string></dict>";
        write(&app.join("Info.plist"), id);
    });
    let ran = w.doze(NONE, &DELETE);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    assert!(
        ran.stderr.contains("is new since you were asked"),
        "{}",
        ran.stderr
    );
    assert!(w.has(Part::App) && !w.has(Part::Files), "{}", ran.stderr);
}

/// Something starts after the last look that all of it waits for, and before the files go: they stay. The project's
/// containers may run by then, so only its lock tells.
#[test]
fn what_starts_right_before_the_files_go_keeps_them() {
    let new = || World::new("files", &[Part::Files, Part::Data, Part::Program]);
    // The last look is the program's, the one before it the files': what starts in the one before that is seen there first.
    let looks = times(new, "processes");
    let vars = times(new, "XDG_CONFIG_HOME");
    type Starts = fn(&Path) -> Box<dyn Any>;
    let rows: [(&str, usize, Starts, &str); 2] = [
        ("processes", looks - 2, project_starts, "late-1"),
        // Right after the files' look saw no app.
        ("XDG_CONFIG_HOME", vars - 1, app_opens, "the Doze app"),
    ];
    for (what, nth, starts, who) in rows {
        let mut w = new();
        let home = w.sb.home();
        let held = Held::default();
        let theirs = held.clone();
        at(&mut w, (what, nth), move || {
            theirs.borrow_mut().push(starts(&home));
        });
        let ran = w.doze(NONE, &DELETE);
        assert_eq!(held.borrow().len(), 1, "{who} started");
        assert_eq!(ran.code, 10, "{who}: {}", ran.stderr);
        let said = format!("is still in use: {who}");
        assert!(ran.stderr.contains(&said), "{said}: {}", ran.stderr);
        assert_eq!(w.left(), [Part::Files, Part::Data, Part::Program], "{who}");
        held.borrow_mut().clear();
        w.host.at_asked = None;
        assert_eq!(w.doze(NONE, &DELETE).code, 0);
        assert_eq!(w.left(), []);
    }
}

/// Something of doze's is back when all the rest is gone, and no step failed: it is said, and the program stays to finish it.
#[test]
fn what_is_back_at_the_end_keeps_the_program() {
    let new = || World::new("back", &[Part::Files, Part::Login, Part::Program]);
    let looks = times(new, "processes");
    let mut w = new();
    let item = doze_os::autostart::path_in(&w.at("me"), None).unwrap();
    at(&mut w, ("processes", looks), move || write(&item, ""));
    let ran = w.doze(NONE, &DELETE);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    assert!(ran.stderr.contains("is still here"), "{}", ran.stderr);
    assert_eq!(w.left(), [Part::Login, Part::Program]);
}

/// The running programs cannot be listed: that is not "nothing runs", and nothing is changed.
#[test]
fn programs_that_cannot_be_listed_stop_the_uninstall() {
    let mut w = World::new("list", &[Part::Names, Part::Files, Part::Data]);
    w.host.unlisted = true;
    let ran = w.doze(NONE, &DELETE);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    let said = "the running programs could not be listed (no list): nothing was changed";
    assert!(ran.stderr.contains(said), "{}", ran.stderr);
    assert_eq!(w.left(), [Part::Names, Part::Files, Part::Data]);
    assert_eq!(w.prompts(), 0);
}

/// The app stays open: its projects run in the engine, which root's script leaves alone, and Docker's place with it. What
/// else needs root goes.
#[test]
fn an_app_that_stays_open_keeps_the_engine() {
    let parts = [Part::Socket, Part::Engine, Part::Names, Part::Files];
    let w = World::new("open", &parts);
    let held = app_opens(&w.sb.home());
    let ran = w.doze(NONE, &DELETE);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    assert_eq!(
        w.left(),
        [Part::Socket, Part::Engine, Part::Files],
        "{}",
        ran.stderr
    );
    drop(held);
    let ran = w.doze(NONE, &DELETE);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(w.left(), []);
}

/// A project keeps its lock where its doze.hcl says, so root's script looks for its daemon among the programs too.
#[test]
fn a_daemon_that_starts_during_the_password_is_found_by_its_arguments() {
    if MAC {
        return; // the engine there is the person's own, and no part of root's script
    }
    let arg = doze_daemon::ctl::ARG;
    for (args, uses) in [
        (format!("/usr/bin/doze\0{arg}\0/w/shop/doze.hcl\0"), true),
        (format!("less\0{arg}.log\0"), false),
    ] {
        let mut w = World::new("proc", &[Part::Engine]);
        let root = w.sb.root.clone();
        w.host.root = Some(Box::new(move |plan| {
            write(&root.join("system/proc/4711/cmdline"), &args);
            on_the_sandbox(&root, plan)
        }));
        let ran = w.doze(NONE, &DELETE);
        assert_eq!(ran.code == 0, !uses, "{}", ran.stderr);
        assert_eq!(w.has(Part::Engine), uses, "{}", ran.stderr);
        let said = "a project (pid 4711) is in use: the engine stays";
        assert_eq!(ran.stderr.contains(said), uses, "{}", ran.stderr);
    }
}
