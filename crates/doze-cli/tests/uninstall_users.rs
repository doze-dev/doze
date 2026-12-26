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
