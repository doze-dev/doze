//! `uninstall` that sticks, as a state table: each place the engine can be in (a fresh machine, installed,
//! uninstalled on purpose, uninstalled then installed again, uninstalled with its data) against the three things
//! that used to put it back or need it: the app's start (`doze containers install` unless the note says
//! uninstalled), a command (`dzc ps`, `doze containers ps`, `dzc`'s first run) and a stack's `up` (its container
//! block reads the same note). Against the same stand-in for launchd as `install`.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::*;
use doze_containers_client::uninstalled::{self as note, Uninstalled};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Fresh,
    Installed,
    Uninstalled,
    Reinstalled,
    DeletedData,
}

const PLACES: [Place; 5] = [
    Place::Fresh,
    Place::Installed,
    Place::Uninstalled,
    Place::Reinstalled,
    Place::DeletedData,
];

/// A Mac with the engine at `place`, and the set the program carries (Doze.app's, Homebrew's libexec).
fn at(place: Place) -> Mac {
    let mac = Mac::new(&format!("gone-{place:?}").to_lowercase());
    let set = mac.set("0.3.0", "aaaaaaaaaaaaaaaa");
    *mac.stand.assets.borrow_mut() = Some(set.display().to_string());
    let run = |inv: &Invocation, args: &[&str]| {
        let (code, out, err) = mac.typed(inv, args);
        assert_eq!(code, 0, "{place:?} {args:?}: {out}{err}");
    };
    match place {
        Place::Fresh => {}
        // `dzc` deletes the data where doze did not install the engine.
        Place::DeletedData => run(&Invocation::dzc(), &["install"]),
        _ => run(&Invocation::doze(), &["install"]),
    }
    match place {
        Place::Uninstalled => run(&Invocation::doze(), &["uninstall"]),
        Place::Reinstalled => {
            run(&Invocation::dzc(), &["uninstall"]);
            run(&Invocation::dzc(), &["install"]);
        }
        Place::DeletedData => run(
            &Invocation::dzc(),
            &["-y", "uninstall", "--delete-data", "--force"],
        ),
        Place::Fresh | Place::Installed => {}
    }
    mac.calls();
    mac
}

fn gone(mac: &Mac) -> Option<Uninstalled> {
    note::read(&mac.home)
}

/// The app's start, as `own::install_engine_at_start` decides: installs unless the note says uninstalled.
fn app_start(mac: &Mac) -> bool {
    let installs = gone(mac).is_none();
    if installs {
        let (code, out, err) = mac.typed(&Invocation::doze(), &["-q", "install"]);
        assert_eq!(code, 0, "{out}{err}");
    }
    installs
}

#[test]
fn every_place_against_the_app_start_a_command_and_a_stack() {
    for place in PLACES {
        let on_purpose = matches!(place, Place::Uninstalled | Place::DeletedData);
        let mac = at(place);
        // A stack's container block reads this note: blocked with why, never a failure in a row.
        assert_eq!(
            gone(&mac).is_some(),
            on_purpose,
            "{place:?}: the stack's note"
        );
        if let Some(g) = gone(&mac) {
            let by = if place == Place::Uninstalled {
                "doze"
            } else {
                "dzc"
            };
            assert_eq!(g.by, by, "{place:?}");
        }
        // A command: one clear problem, and `install` the fix, only when it was uninstalled on purpose.
        for inv in [Invocation::dzc(), Invocation::doze()] {
            let (code, out, err) = mac.typed(&inv, &["ps"]);
            let said = err.contains("the engine is uninstalled (you removed it on");
            assert_eq!(said, on_purpose, "{place:?} {inv:?}: {code} {out}{err}");
            if on_purpose {
                assert_eq!(code, 10, "{err}");
                assert!(err.contains(&format!("{} install", inv.program())), "{err}");
                assert!(
                    mac.plist().is_none(),
                    "{place:?}: dzc's first run set nothing up"
                );
            }
        }
        // The app's start: it installs on a fresh machine and over a present engine, never over the note.
        assert_eq!(app_start(&mac), !on_purpose, "{place:?}: the app's start");
        assert_eq!(
            mac.plist().is_some(),
            !on_purpose,
            "{place:?}: the job after the start"
        );
        assert_eq!(
            gone(&mac).is_some(),
            on_purpose,
            "{place:?}: the note after the start"
        );
    }
}

#[test]
fn uninstall_twice_keeps_the_first_day_and_install_twice_is_one_install() {
    let mac = at(Place::Uninstalled);
    let first = gone(&mac).unwrap();
    let (code, _, err) = mac.dzc(&["uninstall"]);
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains(&format!(
            "the containers engine is already uninstalled (you removed it on {})",
            first.day()
        )),
        "{err}"
    );
    assert!(err.contains("dzc install puts it back"), "{err}");
    assert_eq!(gone(&mac), Some(first), "the note as the first left it");
    assert_eq!(
        mac.calls(),
        Vec::<String>::new(),
        "launchd not asked to change"
    );

    let set = mac.sets.join("0.3.0-aaaaaaaaaaaaaaaa");
    assert_eq!(mac.install(&set).0, 0);
    assert_eq!(gone(&mac), None, "install clears the note");
    let (code, out, _) = mac.install(&set);
    assert_eq!(code, 0);
    assert!(out.contains("is installed"), "{out}");
    assert_eq!(gone(&mac), None);
    assert_eq!(mac.calls().len(), 1, "one bootstrap for the two installs");
}

/// The record of who installed the engine does not read: that is not "nobody". The engine goes only for `--force`, said
/// each time, and its data stays whatever is asked.
#[test]
fn a_record_that_does_not_read_is_not_nobody() {
    for (args, code) in [
        (&["uninstall"][..], 9),
        (&["-y", "uninstall"], 9),
        (&["uninstall", "--delete-data", "--force"], 1),
        (&["-y", "uninstall", "--delete-data", "--force"], 1),
        (&["uninstall", "--force"], 0),
        (&["-y", "uninstall", "--force"], 0),
    ] {
        let mac = at(Place::Installed);
        std::fs::write(note::record(&mac.home), "garbage").unwrap();
        let (got, out, err) = mac.dzc(args);
        assert_eq!(got, code, "{args:?}: {out}{err}");
        assert!(err.contains("cannot be told"), "{args:?}: {out}{err}");
        assert_eq!(mac.copies().is_empty(), code == 0, "{args:?}");
    }
}

/// The engine installed by `dzc` alone, whose data is its to delete.
fn of_dzc_alone(tag: &str) -> Mac {
    let mac = Mac::new(tag);
    let set = mac.set("0.3.0", "aaaaaaaaaaaaaaaa");
    let (code, out, err) = mac.install(&set);
    assert_eq!(code, 0, "{out}{err}");
    mac
}

/// What somebody put beside the engine's files stays with every removal, and is said.
#[test]
fn a_file_of_somebody_elses_beside_the_engine_stays() {
    let mac = of_dzc_alone("gone-beside");
    let containers = mac.home.join("containers");
    let copy = containers.join("engine").join(mac.copies().remove(0));
    let theirs = [
        containers.join("engine/notes.txt"),
        copy.join("letter.txt"),
        containers.join("logs/mine.txt"),
    ];
    for at in &theirs {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, "mine").unwrap();
    }
    std::fs::write(containers.join("logs/engine.log"), "").unwrap();
    let (code, out, err) = mac.dzc(&["-y", "uninstall", "--delete-data", "--force"]);
    assert_eq!(code, 0, "{out}{err}");
    for at in &theirs {
        assert!(
            at.is_file() && out.contains(&at.display().to_string()),
            "{out}"
        );
    }
    assert!(!copy.join("manifest.json").exists());
    assert!(!containers.join("logs/engine.log").exists());
    // A folder with nothing of the engine's in it is no engine.
    let (code, _, err) = mac.dzc(&["uninstall"]);
    assert!(code == 1 && err.contains("already uninstalled"), "{err}");
}

#[test]
fn the_record_keeps_only_the_note_and_doctor_reads_it_as_no_job() {
    let mac = at(Place::Uninstalled);
    assert!(mac.copies().is_empty(), "the engine's copies are gone");
    let text = std::fs::read_to_string(note::record(&mac.home)).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["uninstalled"], "{text}");
    // No set beside the program: the doctor's host rows ask no engine program.
    *mac.stand.assets.borrow_mut() = None;
    let (_, out, err) = mac.dzc(&["doctor", "--quick"]);
    assert!(!out.contains("launchd job"), "no stale job row: {out}{err}");
    assert!(
        out.contains("uninstalled") || err.contains("uninstalled"),
        "{out}{err}"
    );
}

/// A disk that somebody mounted in the data is seen before anything is asked, and what is theirs beside the engine's stays.
#[test]
fn the_data_goes_without_what_is_somebody_elses() {
    let mac = of_dzc_alone("gone-data");
    let data = mac.home.join("containers/data");
    std::fs::create_dir_all(data.join("layers/x")).unwrap();
    std::fs::write(data.join("FORMAT"), "2").unwrap();
    std::fs::write(data.join("photo.jpg"), "mine").unwrap();
    let on = data.join("layers/x");
    let image = mac.home.join("disk.dmg");
    let hdiutil = |args: &[&str], at: &Path| {
        let ran = std::process::Command::new("/usr/bin/hdiutil")
            .args(args)
            .arg(at)
            .output();
        ran.unwrap().status.success()
    };
    assert!(hdiutil(
        &["create", "-size", "4m", "-fs", "HFS+", "-volname", "dz"],
        &image
    ));
    let there = on.display().to_string();
    assert!(hdiutil(
        &["attach", "-nobrowse", "-mountpoint", &there],
        &image
    ));
    std::fs::write(on.join("film"), "mine").unwrap();
    let asks = ["-y", "uninstall", "--delete-data", "--force"];
    let refused = [&["--dry-run"][..], &[]].map(|more| mac.dzc(&[&asks[..], more].concat()));
    let film = on.join("film").is_file();
    // Whoever indexes a new disk is in the way for a moment.
    let ended = (0..100).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        hdiutil(&["detach", "-quiet"], &on)
    });
    assert!(ended && film, "{refused:?}");
    for (code, out, err) in refused {
        assert_ne!(code, 0, "{out}");
        for said in ["nothing was removed", "a disk is mounted at", "unmount it"] {
            assert!(err.contains(said), "{said}: {err}");
        }
    }
    assert!(mac.plist().is_some(), "the engine is as it was");
    let (code, out, err) = mac.dzc(&asks);
    assert_eq!(code, 0, "{out}{err}");
    let photo = data.join("photo.jpg");
    assert!(photo.is_file() && !data.join("layers").exists());
    let said = format!("{} stays: doze did not write it", photo.display());
    assert!(out.contains(&said), "{out}");
}
