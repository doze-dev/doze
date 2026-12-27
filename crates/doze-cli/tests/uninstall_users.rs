//! The container engine that others use too, in a sandbox: what is one person's goes, what is everybody's stays and is said,
//! and a look that fails is never "nobody". On Linux one engine serves the whole computer; a Mac's is one person's, and its
//! other users are the programs that installed it.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/uninstall_world.rs"]
mod world;

use doze_cli::ctx::Refused;
use world::{MAC, NONE, Part, TERMINAL, World, write};

const ANNA: &str = "doze-containers:x:990:501,anna\n";
const ALONE: &str = "doze-containers:x:990:501\n";
const ROOT: &str = "root:x:0:0::/root:/bin/sh\n";
const BEN: &str = "root:x:0:0::/root:/bin/sh\nben:x:1002:990::/home/ben:/bin/sh\n";

type Says = fn(&str) -> Option<(i32, &'static str)>;

/// The lists that say who uses the engine, when one of them cannot.
const FAILING: [(&str, Says); 6] = [
    ("no getent", |_| None),
    ("the group's fails", |list| {
        Some(if list == "group" { (1, "") } else { (0, ROOT) })
    }),
    ("the group's is empty", |list| {
        Some(if list == "group" { (0, "") } else { (0, ROOT) })
    }),
    ("the people's fails", |list| {
        Some(if list == "group" { (0, ALONE) } else { (3, "") })
    }),
    ("the people's names nobody", |list| {
        Some(if list == "group" { (0, ALONE) } else { (2, "") })
    }),
    ("the people's is empty", |list| {
        Some(if list == "group" { (0, ALONE) } else { (0, "") })
    }),
];

/// A Linux machine with the engine and its data, and what `getent` says there.
fn linux(says: Says, more: &[Part]) -> World {
    let mut w = World::new(
        "users",
        &[&[Part::Engine, Part::Files, Part::Data], more].concat(),
    );
    write(&w.at("system/var/lib/doze-containers/layer"), "image");
    w.getent(says);
    w
}

fn has_layer(w: &World) -> bool {
    w.at("system/var/lib/doze-containers/layer").is_file()
}

/// The engine, its data and the group stay when it cannot be told who else uses them, and the list says why; with lists that
/// say nobody does, all of it goes.
#[test]
fn a_list_that_fails_is_not_nobody() {
    if MAC {
        return;
    }
    for (what, says) in FAILING {
        let w = linux(says, &[]);
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{what}: {}", ran.stderr);
        assert!(
            has_layer(&w) && w.has(Part::Engine),
            "{what}: {}",
            ran.stdout
        );
        for said in [
            "who else uses it cannot be told: `getent ",
            "/var/lib/doze-containers",
        ] {
            assert!(ran.stdout.contains(said), "{what}: {}", ran.stdout);
        }
        for plan in w.host.privileged.borrow().iter() {
            assert!(!plan.1.contains("groupdel"), "{what}: {}", plan.1);
        }
    }
    let none: Says = |list| {
        Some(if list == "group" {
            (0, ALONE)
        } else {
            (0, ROOT)
        })
    };
    let w = linux(none, &[]);
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!has_layer(&w) && !w.has(Part::Engine), "{}", ran.stdout);
}

/// A package manager that fails does not say that there is no engine: its data is not deleted from under one.
#[test]
fn a_package_manager_that_fails_is_not_no_engine() {
    if MAC {
        return;
    }
    let none: Says = |list| {
        Some(if list == "group" {
            (0, ALONE)
        } else {
            (0, ROOT)
        })
    };
    let mut w = linux(none, &[]);
    let before = w.host.programs.take().unwrap();
    w.host.programs = Some(Box::new(move |program, args| match program {
        "dpkg-query" => Some((2, String::new())),
        _ => before(program, args),
    }));
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 10, "{}", ran.stderr);
    assert!(
        ran.stderr.contains("cannot be told: `dpkg-query` failed"),
        "{}",
        ran.stderr
    );
    assert!(has_layer(&w), "{}", ran.stdout);
}

/// dpkg still names a package that was removed and not purged, with its version: that is no engine, only its data.
#[test]
fn a_package_that_was_removed_and_not_purged_is_no_engine() {
    if MAC {
        return;
    }
    let mut w = World::new("removed", &[Part::Files]);
    let before = w.host.programs.take().unwrap();
    w.host.programs = Some(Box::new(move |program, args| match program {
        "dpkg-query" => Some((0, "config-files 0.1.11".into())),
        _ => before(program, args),
    }));
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!ran.stdout.contains("container engine"), "{}", ran.stdout);
    let ran = w.doze(NONE, &["containers", "uninstall", "--force"]);
    assert_eq!(ran.code, 1, "{}", ran.stderr);
}

/// A Mac's record of who installed the engine that does not read: the engine stays.
#[test]
fn a_macs_record_that_does_not_read_is_not_nobody() {
    if !MAC {
        return;
    }
    let w = World::new("users", &[Part::Engine, Part::Files]);
    write(&w.sb.home().join("containers/engine/state.json"), "garbage");
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(w.has(Part::Engine), "{}", ran.stdout);
    assert!(
        ran.stdout.contains("who else uses it cannot be told"),
        "{}",
        ran.stdout
    );
}

const NOBODY: Says = |list| {
    Some(if list == "group" {
        (0, ALONE)
    } else {
        (0, ROOT)
    })
};

/// Another doze home of the same person has a project that sleeps: its volumes are in the one engine there is.
#[test]
fn another_doze_home_with_a_project_uses_the_engine() {
    if MAC {
        return;
    }
    for (args, code) in [
        (&["--yes", "uninstall", "--delete-data"][..], 0),
        (
            &["containers", "uninstall", "--delete-data", "-y", "--force"],
            1,
        ),
    ] {
        let w = linux(NOBODY, &[]);
        let other = w.another_home();
        let ran = w.doze(NONE, args);
        assert_eq!(ran.code, code, "{args:?}: {}{}", ran.stdout, ran.stderr);
        assert!(has_layer(&w) && w.has(Part::Engine), "{args:?}");
        let said = format!("the doze home {}", other.display());
        assert!(World::says(&ran, &said), "{args:?}: {}", ran.stdout);
        assert!(!w.at("system/left-the-group").exists());
        assert!(other.join("projects/blog-1/project.json").is_file());
        // The list that has it stays with the engine.
        assert!(w.sb.home().join("homes").is_file(), "{args:?}");
    }
    // One on a disk that is not connected may have some, and so may each in a list that cannot be read. The list stays, and
    // the next run says the same.
    let list = |w: &World| w.sb.home().join("homes");
    for unread in [false, true] {
        let w = linux(NOBODY, &[]);
        write(&list(&w), "/mnt/not-connected/doze\n");
        if unread {
            std::fs::remove_file(list(&w)).unwrap();
            std::fs::create_dir(list(&w)).unwrap();
        }
        for _ in 0..2 {
            let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
            assert_eq!(ran.code, 0, "{unread}: {}{}", ran.stdout, ran.stderr);
            assert!(has_layer(&w) && w.has(Part::Engine), "{}", ran.stdout);
            assert!(list(&w).exists(), "{unread}: {}", ran.stdout);
        }
    }
    // One with no project in it uses nothing.
    let w = linux(NOBODY, &[]);
    let other = w.another_home();
    std::fs::remove_dir_all(other.join("projects/blog-1")).unwrap();
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!has_layer(&w) && !w.has(Part::Engine), "{}", ran.stdout);
}

/// A volume in the engine names a project that this home does not have: the data stays, and whose it is is said. The engine
/// says it, or its own record of its volumes where none answers.
#[test]
fn volumes_of_another_homes_project_stay() {
    if MAC {
        return;
    }
    let record = "system/var/lib/doze-containers/state/volumes.json";
    let volumes =
        |of: &str| format!(r#"{{"x":{{"name":"x","labels":{{"dev.doze.stack":"{of}"}}}}}}"#);
    for asleep in [false, true] {
        for (of, stays) in [("blog", true), ("shop", false)] {
            let w = linux(NOBODY, &[]);
            let named = r#"{"schema": 1, "config": "/w/shop/doze.hcl", "name": "shop"}"#;
            write(&w.sb.home().join("projects/shop-1/project.json"), named);
            write(&w.at(record), &volumes(of));
            let engine = (!asleep).then(|| w.engine_with_volumes_of(&[of]));
            let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
            drop(engine);
            assert_eq!(ran.code, 0, "{of} {asleep}: {}{}", ran.stdout, ran.stderr);
            assert_eq!(has_layer(&w), stays, "{of} {asleep}: {}", ran.stdout);
            assert!(!w.has(Part::Engine), "{of} {asleep}: {}", ran.stdout);
            assert_eq!(ran.stdout.contains("volumes of blog"), stays);
            assert_eq!(ran.stdout.contains("sudo rm -rf '"), stays);
        }
    }
    // Only root can read whose they are, or nobody: nothing of the engine goes, and it says why.
    for (text, why) in [
        ("{ garbage", "cannot be told"),
        (&volumes("blog"), "(blog)"),
    ] {
        let mut w = linux(NOBODY, &[]);
        write(&w.at(record), text);
        let root = w.sb.root.clone();
        let mode = move |m| {
            use std::os::unix::fs::PermissionsExt as _;
            let m = std::fs::Permissions::from_mode(m);
            std::fs::set_permissions(root.join(record), m).unwrap();
        };
        mode(0o0);
        let root = w.sb.root.clone();
        w.host.root = Some(Box::new(move |plan| {
            mode(0o600);
            let went = world::on_the_sandbox(&root, plan);
            mode(0o0);
            went
        }));
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 10, "{}{}", ran.stdout, ran.stderr);
        assert!(ran.stderr.contains(why), "{}", ran.stderr);
        assert!(has_layer(&w) && w.has(Part::Engine), "{}", ran.stderr);
    }
}

/// Root's part fails, or the engine cannot be removed for now: its data is still there, and so are the projects' records, for
/// they say whose the volumes are. The next run takes all of it.
#[test]
fn the_projects_wait_for_the_engines_data() {
    if MAC {
        return;
    }
    for stuck in [false, true] {
        let mut w = linux(NOBODY, &[]);
        let named = r#"{"schema": 1, "config": "/w/shop/doze.hcl", "name": "shop"}"#;
        write(&w.sb.home().join("projects/shop-1/project.json"), named);
        write(
            &w.at("system/var/lib/doze-containers/state/volumes.json"),
            r#"{"x":{"name":"x","labels":{"dev.doze.stack":"shop"}}}"#,
        );
        // An engine from a tarball, without the uninstaller that comes with it.
        let loose = w.at("system/usr/local/lib/doze-containers");
        let root = w.host.root.take();
        if stuck {
            std::fs::remove_file(w.at("system/package")).unwrap();
            write(&loose.join("doze-containerd"), "");
        } else {
            w.host.root = Some(Box::new(|_| Err(Refused::Failed("apt is locked".into()))));
        }
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 10, "{stuck}: {}{}", ran.stdout, ran.stderr);
        assert!(
            has_layer(&w) && w.has(Part::Data),
            "{stuck}: {}",
            ran.stderr
        );
        assert!(
            ran.stderr
                .contains("stays until the engine's data is deleted"),
            "{stuck}: {}",
            ran.stderr
        );
        if stuck {
            std::fs::remove_dir_all(&loose).unwrap();
        }
        w.host.root = root;
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{stuck}: {}{}", ran.stdout, ran.stderr);
        assert!(
            !has_layer(&w) && w.left().is_empty(),
            "{stuck}: {}",
            ran.stdout
        );
    }
}

/// Somebody joins the group while the password is waited for: root's script reads the group once more, and the engine and its
/// data stay. One that is there from before, and the person who asks, stop nothing.
#[test]
fn who_joins_while_the_password_waits_keeps_the_engine() {
    if MAC {
        return;
    }
    let rows = [
        (ANNA, ROOT, "the user anna uses it now"),
        (ALONE, BEN, "the user ben uses it now"),
        (ALONE, "", ""),
        (ALONE, ROOT, ""),
    ];
    for (group, people, said) in rows {
        for args in [
            &["--yes", "uninstall", "--delete-data"][..],
            &["containers", "uninstall", "--delete-data", "-y", "--force"],
        ] {
            let mut w = linux(NOBODY, &[Part::Socket]);
            let root = w.sb.root.clone();
            w.host.root = Some(Box::new(move |plan| {
                write(&root.join("system/getent-group"), group);
                write(&root.join("system/getent-passwd"), people);
                world::on_the_sandbox(&root, plan)
            }));
            let ran = w.doze(NONE, args);
            assert_eq!(
                ran.code == 0,
                said.is_empty(),
                "{group}{people}: {}",
                ran.stderr
            );
            assert!(ran.stderr.contains(said), "{said}: {}", ran.stderr);
            let to = std::fs::read_link(w.at("system/var/run/docker.sock")).unwrap();
            let back = to == std::path::Path::new("/other/docker.sock");
            // Docker's place leads to the engine for as long as that is there.
            assert!(
                back == said.is_empty() || args[0] == "containers",
                "{group}{people}"
            );
            assert_eq!(has_layer(&w), !said.is_empty(), "{group}{people}");
            assert_eq!(w.has(Part::Engine), !said.is_empty(), "{group}{people}");
        }
    }
}

/// Whom a Linux machine's engine is shared with, or may be: what is said of them, by `getent` and by doze.
fn shared_with() -> Vec<(&'static str, Says, [&'static str; 2])> {
    if MAC {
        return Vec::new();
    }
    let others: Says = |list| Some(if list == "group" { (0, ANNA) } else { (0, BEN) });
    let mut rows = vec![("others", others, ["anna", "ben"])];
    rows.extend(FAILING.map(|(what, says)| (what, says, ["cannot be told", "getent"])));
    rows
}

/// `doze containers uninstall` takes the engine of the whole computer: the others are named before it does, their data is
/// never deleted, and a plain yes is not enough.
#[test]
fn the_engines_own_uninstall_refuses_what_is_others() {
    for (what, says, names) in shared_with() {
        // Refused: the data whatever is said, and the engine without a word for the others.
        for (args, code) in [
            (&["--delete-data"][..], 1),
            (&["--delete-data", "-y"], 1),
            (&["--delete-data", "-y", "--force"], 1),
            (&["--delete-data", "--force"], 1),
            (&["-y"], 9),
            (&[], 9),
        ] {
            let w = linux(says, &[]);
            let ran = w.doze(NONE, &[&["containers", "uninstall"][..], args].concat());
            assert_eq!(ran.code, code, "{what} {args:?}: {}", ran.stderr);
            for name in names {
                assert!(
                    ran.stderr.contains(name),
                    "{what} {args:?} {name}: {}",
                    ran.stderr
                );
            }
            assert!(has_layer(&w) && w.has(Part::Engine), "{what} {args:?}");
            assert_eq!(w.prompts(), 0, "{what} {args:?}");
        }
    }
}

/// It asks with the names of the others before the question, and what goes for a yes is the engine alone.
#[test]
fn the_engines_own_uninstall_names_the_others_and_keeps_their_data() {
    if MAC {
        return;
    }
    for (what, says, names) in shared_with() {
        for (answer, goes) in [("n", false), ("y", true)] {
            let w = linux(says, &[]);
            w.types(&[answer]);
            let ran = w.doze(TERMINAL, &["containers", "uninstall"]);
            let question = ran
                .stderr
                .find("Go on?")
                .unwrap_or_else(|| panic!("{what}: {}", ran.stderr));
            for name in names {
                assert!(
                    ran.stderr.find(name).is_some_and(|at| at < question),
                    "{what}: {}",
                    ran.stderr
                );
            }
            assert_eq!(w.has(Part::Engine), !goes, "{what}: {}", ran.stderr);
            assert!(has_layer(&w), "{what}");
        }
        // With --force it goes unasked, who else uses it is said all the same, and the data and the group stay.
        for args in [&["--force"][..], &["-y", "--force"]] {
            let w = linux(says, &[]);
            let ran = w.doze(NONE, &[&["containers", "uninstall"], args].concat());
            assert_eq!(ran.code, 0, "{what}: {}", ran.stderr);
            assert!(!w.has(Part::Engine) && has_layer(&w), "{what}");
            for name in names {
                assert!(ran.stderr.contains(name), "{what} {args:?}: {}", ran.stderr);
            }
            let ran = w.host.privileged.borrow();
            assert!(ran.iter().all(|p| !p.1.contains("groupdel")));
        }
    }
    // One's own engine is as before.
    let none: Says = |list| {
        Some(if list == "group" {
            (0, ALONE)
        } else {
            (0, ROOT)
        })
    };
    let w = linux(none, &[]);
    let ran = w.doze(
        NONE,
        &["containers", "uninstall", "--delete-data", "-y", "--force"],
    );
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!w.has(Part::Engine) && !has_layer(&w));
}

/// The engine stays for others: the person's own Docker context goes, for they leave the group. Docker's default place is the
/// whole computer's and stays, said with the way back. A `dzc` of their own still needs the context.
#[test]
fn what_docker_has_of_an_engine_that_stays_goes_or_is_named() {
    if MAC {
        return;
    }
    let others: Says = |list| {
        Some(if list == "group" {
            (0, ANNA)
        } else {
            (0, ROOT)
        })
    };
    for dzc in [false, true] {
        let mut w = linux(others, &[Part::Socket, Part::Context]);
        if dzc {
            w.with_dzc();
        }
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{dzc}: {}", ran.stderr);
        assert!(w.has(Part::Socket) && w.has(Part::Engine), "{dzc}");
        assert_eq!(w.has(Part::Context), dzc, "{}", ran.stdout);
        assert_eq!(
            ran.stdout.contains("the Docker context"),
            dzc,
            "{}",
            ran.stdout
        );
        for said in [
            "doze as Docker's default",
            "sudo ln -sfn '/other/docker.sock' ",
        ] {
            assert!(ran.stdout.contains(said), "{dzc} {said}: {}", ran.stdout);
        }
        // The record stays with the place it gives back.
        assert!(w.sb.home().join("containers/default-socket.json").is_file());
    }
}

/// A person's own `dzc` uses the engine whoever set that up. A Mac's record of the engine names it only when it did itself, and
/// with a folder that goes when Homebrew brings a newer one.
#[test]
fn a_dzc_that_no_record_names_keeps_the_engine_and_its_data() {
    let record = |w: &World| {
        let doors = serde_json::json!({"doors": [{"program": "dzc", "set": w.at("Cellar/dzc/1")}]});
        write(
            &w.sb.home().join("containers/engine/state.json"),
            &doors.to_string(),
        );
    };
    for (args, code) in [
        (&["--yes", "uninstall", "--delete-data"][..], 0),
        (
            &["containers", "uninstall", "--delete-data", "-y", "--force"],
            1,
        ),
    ] {
        for (gone_folder, brew) in [(false, false), (true, false), (false, true)] {
            let mut w = World::new("dzc", &[Part::Engine, Part::Files]);
            let data = match MAC {
                true => w.sb.home().join("containers/data/FORMAT"),
                false => w.at("system/var/lib/doze-containers/layer"),
            };
            write(&data, "image");
            if gone_folder {
                record(&w);
            }
            match brew {
                // The `PATH` that `sudo` gives has not got it.
                true => write(&w.at("system/opt/homebrew/bin/dzc"), ""),
                false => w.with_dzc(),
            }
            let what = format!("{args:?} {gone_folder} {brew}");
            let ran = w.doze(NONE, args);
            assert_eq!(ran.code, code, "{what}: {}{}", ran.stdout, ran.stderr);
            assert!(w.has(Part::Engine) && data.is_file(), "{what}");
            assert!(World::says(&ran, "dzc ("), "{what}: {}", ran.stdout);
            assert_eq!(w.prompts(), 0, "{what}");
        }
    }
}

/// With no `dzc` here a record of one whose folder is gone keeps nothing.
#[test]
fn a_dzc_that_is_gone_keeps_nothing() {
    if !MAC {
        return;
    }
    let w = World::new("no-dzc", &[Part::Engine, Part::Files]);
    let doors = serde_json::json!({"doors": [{"program": "dzc", "set": w.at("Cellar/dzc/1")}]});
    let state = w.sb.home().join("containers/engine/state.json");
    write(&state, &doors.to_string());
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!w.has(Part::Engine), "{}", ran.stdout);
}

/// `dzc` uses this home's names, routes and certificate authority where the computer has none of the set-up: they stay, and the
/// list says for whom.
#[test]
fn names_that_dzc_uses_stay_without_the_set_up() {
    for args in [
        &["--yes", "uninstall"][..],
        &["--yes", "uninstall", "--delete-data"],
    ] {
        for dzc in [true, false] {
            let mut w = World::new("no-setup", &[Part::Files]);
            let home = w.sb.home();
            write(&home.join("names.json"), "{}");
            write(&home.join("routes.json"), "{}");
            doze_names::ca::Ca::load_or_create(&home.join("ca")).unwrap();
            if dzc {
                w.with_dzc();
            }
            doze_names::trust_store::fake::install(doze_names::trust_store::fake::Store::default());
            let ran = w.doze(NONE, args);
            doze_names::trust_store::fake::take();
            assert_eq!(ran.code, 0, "{}", ran.stderr);
            assert!(!w.has(Part::Files));
            for file in ["names.json", "routes.json", "ca/root.crt", "ca/root.key"] {
                assert_eq!(home.join(file).is_file(), dzc, "{args:?}: {file}");
            }
            let said = ran.stdout.contains("used by dzc (");
            assert_eq!(said, dzc, "{}", ran.stdout);
        }
    }
}

/// `dzc uninstall --delete-data` with `more` in front, by a `dzc` that is not doze's.
fn dzc(w: &World, term: doze_cli::Terminals, args: &[&str]) -> world::fixture::Ran {
    world::fixture::run_dzc_alone(&w.sb, &w.host, term, args)
}

/// An engine with an image in its data; where that is.
fn with_an_image(tag: &str, parts: &[Part]) -> (World, std::path::PathBuf) {
    let w = World::new(tag, &[&[Part::Engine, Part::Files][..], parts].concat());
    let at = match MAC {
        true => w.sb.home().join("containers/data/FORMAT"),
        false => w.at("system/var/lib/doze-containers/layer"),
    };
    write(&at, "image");
    (w, at)
}

const DELETE: [&str; 4] = ["-y", "uninstall", "--delete-data", "--force"];

/// The projects' databases are in the engine: `dzc` keeps them for the Doze that is there, however that is found.
#[test]
fn dzc_deletes_no_data_that_doze_uses() {
    type Stage = fn(&World);
    let mut rows: Vec<(&str, Stage, &str)> = vec![
        (
            "app",
            |w| std::fs::create_dir_all(w.at("system/Applications/Doze.app")).unwrap(),
            "Doze.app)",
        ),
        (
            "local",
            |w| write(&w.at("me/.local/bin/doze"), ""),
            "/doze)",
        ),
        (
            "brew",
            |w| write(&w.at("system/opt/homebrew/bin/doze"), ""),
            "/doze)",
        ),
        ("deb", |w| write(&w.at("system/usr/bin/doze"), ""), "/doze)"),
        (
            "names",
            |w| {
                let odd = w.at("odd/place/doze");
                write(&odd, "");
                write(
                    &w.sb.home().join("names-users/doze"),
                    &odd.display().to_string(),
                );
            },
            "odd/place/doze)",
        ),
    ];
    if MAC {
        let door: Stage = |w| {
            write(&w.at("set/manifest.json"), "{}");
            doze_door(w, "set");
        };
        rows.push(("door", door, "/set)"));
    }
    for (tag, stage, said) in rows {
        let (w, data) = with_an_image(tag, &[]);
        stage(&w);
        for args in [&DELETE[..], &["uninstall", "--delete-data", "--dry-run"]] {
            let ran = dzc(&w, NONE, args);
            assert_eq!(ran.code, 1, "{tag}: {}{}", ran.stdout, ran.stderr);
            for said in [
                said,
                "nothing removed",
                "doze uninstall takes Doze off first",
            ] {
                assert!(ran.stderr.contains(said), "{tag} {said}: {}", ran.stderr);
            }
            assert!(w.has(Part::Engine) && data.is_file(), "{tag}");
            assert_eq!(w.prompts(), 0, "{tag}");
        }
        // Without the data it goes as before.
        let ran = dzc(&w, NONE, &["-y", "uninstall"]);
        assert_eq!(ran.code, 0, "{tag}: {}", ran.stderr);
        assert!(!w.has(Part::Engine) && data.is_file(), "{tag}");
    }
}

/// The engine's record: doze installed it from the folder `set` of the sandbox.
fn doze_door(w: &World, set: &str) {
    let doors = serde_json::json!({"doors": [{"program": "doze", "set": w.at(set)}]});
    let at = w.sb.home().join("containers/engine/state.json");
    write(&at, &doors.to_string());
}

/// The app that runs is there, wherever it is.
#[test]
fn dzc_deletes_no_data_while_doze_runs() {
    let (w, data) = with_an_image("runs", &[]);
    let lock = w.sb.home().join("desk/app.lock");
    write(&lock, "");
    let held = doze_os::fs::try_lock(&lock).unwrap().unwrap();
    let ran = dzc(&w, NONE, &DELETE);
    assert_eq!(ran.code, 1, "{}", ran.stderr);
    assert!(
        ran.stderr.contains("Doze, which runs now"),
        "{}",
        ran.stderr
    );
    assert!(w.has(Part::Engine) && data.is_file());
    drop(held);
    assert_eq!(dzc(&w, NONE, &DELETE).code, 0);
    assert!(!data.exists());
}

/// No Doze, or only what one that is gone wrote down: the data is `dzc`'s to delete. Projects that were left are named first.
#[test]
fn dzc_deletes_the_data_once_doze_is_gone() {
    for (tag, stale, projects) in [
        ("never", false, false),
        ("stale", true, false),
        ("left", false, true),
        ("both", true, true),
    ] {
        let parts: &[Part] = if projects { &[Part::Data] } else { &[] };
        let (w, data) = with_an_image(tag, parts);
        if stale {
            write(&w.sb.home().join("names-users/doze"), "/nowhere/doze");
            world::link(&w.at("me/.local/bin/doze"), &w.at("nowhere/doze"));
            if MAC {
                doze_door(&w, "gone");
            }
        }
        let named = "No Doze is found on this computer";
        if projects {
            let ran = dzc(&w, NONE, &DELETE[..3]);
            assert_eq!(ran.code, 9, "{tag}: {}", ran.stderr);
            assert!(ran.stderr.contains(named) && data.is_file(), "{tag}");
            w.types(&["n"]);
            let ran = dzc(&w, TERMINAL, &["uninstall", "--delete-data"]);
            assert!(ran.stderr.contains(named) && data.is_file(), "{tag}");
        }
        let ran = dzc(&w, NONE, &DELETE);
        assert_eq!(ran.code, 0, "{tag}: {}", ran.stderr);
        assert_eq!(
            ran.stderr.contains(named),
            projects,
            "{tag}: {}",
            ran.stderr
        );
        assert!(!w.has(Part::Engine) && !data.exists(), "{tag}");
    }
}

/// Doze is on the computer, and the home is a `DOZE_HOME`: Doze uses it when something of its is in there.
#[test]
fn in_a_doze_home_dzc_goes_by_what_doze_has_there() {
    for (tag, parts, goes) in [("empty", &[][..], true), ("project", &[Part::Data], false)] {
        let (mut w, data) = with_an_image(tag, parts);
        write(&w.at("me/.local/bin/doze"), "");
        w.of_a_doze_home();
        let ran = dzc(&w, NONE, &DELETE);
        assert_eq!(ran.code == 0, goes, "{tag}: {}", ran.stderr);
        assert_eq!(data.exists(), !goes, "{tag}");
        let way = format!(
            "with DOZE_HOME={}, doze uninstall --delete-data",
            w.sb.home().display()
        );
        assert_eq!(ran.stderr.contains(&way), !goes, "{tag}: {}", ran.stderr);
    }
}
