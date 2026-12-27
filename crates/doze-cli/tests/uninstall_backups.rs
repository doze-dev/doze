//! What `doze uninstall` does with backups, with restores that are not done, and with what a person did to doze's own files:
//! in the person's own home and in another `DOZE_HOME`.
#![cfg(any(target_os = "macos", target_os = "linux"))] // WHY: the engine, the link and the sh script
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/uninstall_world.rs"]
mod world;

use doze_backup::manifest::{FORMAT, Manifest};
use doze_backup::note::{Held, Note};
use doze_backup::written::Written;
use doze_backup::{Place, Spot, shelf};
use std::path::{Path, PathBuf};
use std::process::Command;
use world::{MAC, NONE, Part, TERMINAL, World, is_there, link, on_the_sandbox, write};

/// A computer whose doze home is the person's own, or another one that doze made.
fn world(own: bool, parts: &[Part]) -> World {
    let mut w = World::new("backups", parts);
    if !own {
        w.of_a_doze_home();
        let registry = r#"{"_format": {"ip": "", "format": 2}}"#;
        write(&w.sb.home().join("names.json"), registry);
    }
    w
}

fn finish(b: Written, before_restore: bool) -> PathBuf {
    let at = b.path().to_owned();
    let manifest = Manifest {
        format: FORMAT,
        before_restore,
        ..Manifest::default()
    };
    b.finish(&manifest).unwrap();
    at
}

fn backup(home: &Path, stack: &str, stamp: &str) -> PathBuf {
    let dir = shelf::made(home, stack).unwrap();
    finish(shelf::begin(&dir, "", stamp).unwrap(), false)
}

/// Two of shop, one of them from before a restore, and one of blog.
fn three(home: &Path) -> [PathBuf; 3] {
    let before = shelf::begin_before(&shelf::made(home, "shop").unwrap(), "2026-01-02-000000");
    [
        backup(home, "blog", "2026-01-01-000000"),
        backup(home, "shop", "2026-01-01-000000"),
        finish(before.unwrap(), true),
    ]
}

/// The line of `text` that has `what` in it.
fn line<'t>(text: &'t str, what: &str) -> &'t str {
    text.lines()
        .find(|l| l.contains(what))
        .unwrap_or_else(|| panic!("no {what}: {text}"))
}

fn old(at: &Path) {
    let then = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    let f = std::fs::File::options().write(true).open(at).unwrap();
    f.set_modified(then).unwrap();
}

#[test]
fn a_backup_stays_and_is_named_unless_it_is_asked_for() {
    for own in [true, false] {
        let w = world(own, &[Part::Files]);
        let home = w.sb.home();
        let all = three(&home);
        let counted = "1 of blog, 2 of shop (1 from before a restore)";
        for dry in [true, false] {
            let args = [
                &["--yes", "uninstall"][..],
                &["--dry-run"][..usize::from(dry)],
            ]
            .concat();
            let ran = w.doze(NONE, &args);
            assert_eq!(ran.code, 0, "{own}: {}", ran.stderr);
            assert!(all.iter().all(|b| b.is_file()), "{own}");
            let said = line(&ran.stdout, "3 backups");
            assert!(said.contains(counted), "{said}");
            assert!(
                said.contains(&home.join("backups").display().to_string()),
                "{said}"
            );
        }
        assert!(!home.join("modules").exists(), "{own}");
        let ran = w.doze(NONE, &["uninstall", "--delete-data", "--dry-run"]);
        let goes = ran.stdout.split("This stays").next().unwrap();
        let said = line(goes, "3 backups");
        assert!(
            said.contains(counted) && said.contains("the only copy"),
            "{said}"
        );
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{own}: {}", ran.stderr);
        assert!(!home.exists(), "{own}: {}", ran.stdout);
    }
}

/// The typed word is asked for beside the line that says how many there are.
#[test]
fn the_question_of_the_data_says_how_many_backups() {
    let w = world(true, &[Part::Files]);
    let home = w.sb.home();
    let one = backup(&home, "shop", "2026-01-01-000000");
    w.types(&["y", ""]);
    let ran = w.doze(TERMINAL, &["uninstall"]);
    let asked = ran.stderr.split("Your data stays").nth(1).unwrap();
    assert!(line(asked, "1 backup").contains("1 of shop"), "{asked}");
    assert!(one.is_file());
}

/// A backup made while the password is asked was not in the list.
#[test]
fn a_backup_that_is_new_since_the_yes_stays() {
    let mut w = world(true, &[Part::Names, Part::Files]);
    let home = w.sb.home();
    let seen = backup(&home, "shop", "2026-01-01-000000");
    let root = w.host.root.take().unwrap();
    w.host.root = Some(Box::new(move |plan| {
        backup(&home, "shop", "2026-01-02-000000");
        root(plan)
    }));
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 10, "{}", ran.stdout);
    let new = seen.with_file_name("2026-01-02-000000.tar");
    assert!(new.is_file() && !seen.exists());
    assert!(
        ran.stderr.contains("is new since you were asked"),
        "{}",
        ran.stderr
    );
}

/// A home with nothing but backups in it is one that doze made. What only has a backup's name is not one, and stays.
#[test]
fn a_backup_is_told_by_what_is_in_it() {
    let mut w = World::new("backups", &[]);
    w.of_a_doze_home();
    let home = w.sb.home();
    let one = backup(&home, "shop", "2026-01-01-000000");
    let mine = home.join("backups/shop/photos.tar");
    write(&mine, "mine");
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!one.exists() && mine.is_file(), "{}", ran.stdout);
    assert!(ran.stdout.contains("photos.tar"), "{}", ran.stdout);
}

/// Somebody keeps them on another disk: the link goes, the backups stay, and the list says where they are.
#[test]
fn backups_behind_a_link_stay_and_are_said() {
    for own in [true, false] {
        let w = world(own, &[Part::Files]);
        let home = w.sb.home();
        let all = three(&home);
        std::fs::rename(home.join("backups"), w.at("disk")).unwrap();
        link(&home.join("backups"), &w.at("disk"));
        let disk = std::fs::canonicalize(w.at("disk")).unwrap();
        let disk = disk.display().to_string();
        let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
        assert!(
            line(&ran.stdout, "3 backups").contains(&disk),
            "{}",
            ran.stdout
        );
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{own}: {}", ran.stderr);
        assert!(!is_there(&home), "{own}");
        for b in &all {
            let b = b.strip_prefix(home.join("backups")).unwrap();
            assert!(w.at("disk").join(b).is_file(), "{own}: {}", b.display());
        }
        assert!(ran.stdout.contains(&disk), "{}", ran.stdout);
    }
}

/// What a doze that was killed left half written goes, though the backups beside it stay.
#[test]
fn a_backup_that_was_left_half_written_goes() {
    for own in [true, false] {
        let w = world(own, &[Part::Files]);
        let home = w.sb.home();
        let one = backup(&home, "shop", "2026-01-01-000000");
        let left = home.join("backups/shop/2026-01-02-000000.tar.part");
        std::fs::copy(&one, &left).unwrap();
        old(&left);
        let mine = home.join("backups/shop/film.tar.part");
        write(&mine, "mine");
        old(&mine);
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(ran.code, 0, "{own}: {}", ran.stderr);
        assert!(one.is_file() && mine.is_file() && !left.exists(), "{own}");
        assert!(ran.stdout.contains("film.tar.part"), "{}", ran.stdout);
    }
}

/// Nothing at all is changed, and the words `said` are there.
fn refused(w: &World, said: &[&str]) {
    for data in [&[][..], &["--delete-data"]] {
        let ran = w.doze(NONE, &[&["--yes", "uninstall"], data].concat());
        assert_eq!(ran.code, 10, "{}{}", ran.stdout, ran.stderr);
        for said in said.iter().chain(&["nothing was changed"]) {
            assert!(ran.stderr.contains(said), "{said}: {}", ran.stderr);
        }
        assert!(w.has(Part::Files) && w.has(Part::Data));
    }
}

#[test]
fn a_backup_that_is_being_written_stops_the_uninstall() {
    for own in [true, false] {
        let w = world(own, &[Part::Files, Part::Data]);
        let home = w.sb.home();
        let dir = shelf::made(&home, "shop").unwrap();
        let writes = shelf::begin(&dir, "", "2026-01-01-000000").unwrap();
        refused(
            &w,
            &["a backup or a restore of shop is under way", "wait until"],
        );
        drop(writes);
        let restores = shelf::alone(&home, "shop").unwrap().unwrap();
        refused(
            &w,
            &["a backup or a restore of shop is under way", "wait until"],
        );
        drop(restores);
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{own}: {}", ran.stderr);
        assert!(!home.exists(), "{own}: {}", ran.stdout);
    }
}

fn restore(home: &Path, project: &Path, kept: Option<PathBuf>) -> Held {
    let spot = Spot {
        block: "db".into(),
        place: Place::Folder(home.join("projects/shop-1/clusters/db")),
        part: "data".into(),
    };
    let note = Note {
        project: project.to_owned(),
        stack: "shop".into(),
        kept,
        spots: vec![spot],
        ..Note::default()
    };
    Held::begin(home, "2026-01-01-000000", note).unwrap()
}

/// Its old data is in one file, and only doze puts it back: a restore that is not done is finished first.
#[test]
fn a_restore_that_is_not_done_stops_the_uninstall() {
    for own in [true, false] {
        let w = world(own, &[Part::Files, Part::Data]);
        let (home, shop) = (w.sb.home(), w.at("shop"));
        std::fs::create_dir_all(&shop).unwrap();
        let kept = backup(&home, "shop", "2026-01-01-000000");
        let held = restore(&home, &shop, Some(kept.clone()));
        refused(&w, &["a restore of db in ", " is under way", "wait until"]);
        drop(held);
        let halfway = "was stopped halfway, and its old data is not put back yet";
        refused(&w, &[halfway, "doze restore --undo", "doze reset db"]);
        std::fs::remove_dir_all(&shop).unwrap();
        refused(
            &w,
            &[halfway, "that folder is gone", &kept.display().to_string()],
        );
        std::fs::remove_dir_all(home.join("restores")).unwrap();
        write(&home.join("restores/2026-01-01-000000-7.json"), "{ garbage");
        refused(&w, &["does not read", "delete that file"]);
    }
}

/// The program and the engine that would finish it go with one's own home, whichever home it is in.
#[test]
fn a_restore_in_another_doze_home_stops_the_uninstall() {
    let w = world(true, &[Part::Files, Part::Data]);
    let other = w.at("other");
    drop(restore(&other, &w.at("shop"), None));
    write(
        &w.sb.home().join("homes"),
        &format!("{}\n", other.display()),
    );
    refused(&w, &["was stopped halfway, and its data is half replaced"]);
}

/// One that is over says which tasks ran on the data: it stays with the data, and goes with it.
#[test]
fn the_note_of_a_restore_that_is_over_goes_with_the_projects() {
    for own in [true, false] {
        let w = world(own, &[Part::Files, Part::Data]);
        let home = w.sb.home();
        let mut held = restore(&home, &w.at("shop"), None);
        held.placed(Default::default()).unwrap();
        drop(held);
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(ran.code, 0, "{own}: {}", ran.stderr);
        let notes = std::fs::read_dir(home.join("restores")).unwrap().count();
        assert_eq!(notes, 1, "{own}");
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{own}: {}", ran.stderr);
        assert!(!home.exists(), "{own}: {}", ran.stdout);
    }
}

/// The daemon of the shared containers has no record of a project, and its folder is data all the same.
#[test]
fn the_shared_containers_folder_is_known_by_what_is_shared() {
    for own in [true, false] {
        let w = world(own, &[Part::Files]);
        let dir = w.sb.home().join("projects/shared-1");
        let shares = r#"{"postgres-18": {"settings": {"image": "postgres:18"}, "ports": {"web": 8080}, "projects": []}}"#;
        write(&dir.join("shares.json"), shares);
        let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
        assert!(ran.stdout.contains("your projects' data"), "{}", ran.stdout);
        assert!(!ran.stdout.contains("does not know"), "{}", ran.stdout);
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{own}: {}", ran.stderr);
        assert!(!w.sb.home().exists(), "{own}: {}", ran.stdout);
    }
}

/// Doze tells people to add to a report before they attach it.
#[test]
fn a_report_that_somebody_added_to_stays() {
    for own in [true, false] {
        let w = world(own, &[Part::Files]);
        let ran = w.doze(NONE, &["bug"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        let reports = w.sb.home().join("reports");
        let one = std::fs::read_dir(&reports).unwrap().next().unwrap();
        let one = one.unwrap().path();
        let theirs = reports.join("doze-bug-1795311937.md");
        let text = std::fs::read_to_string(&one).unwrap();
        write(&theirs, &format!("{text}\nIt fails when I click Up.\n"));
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(ran.code, 0, "{own}: {}", ran.stderr);
        assert!(!one.exists() && theirs.is_file(), "{own}: {}", ran.stdout);
        let said = line(&ran.stdout, "doze-bug-1795311937.md");
        assert!(said.contains("a file doze does not know"), "{said}");
    }
}

/// What is not doze's is called what it is, and many of them in one line say what they take.
#[test]
fn what_doze_does_not_know_is_called_what_it_is() {
    let w = world(true, &[Part::Files]);
    let home = w.sb.home();
    write(&home.join("letters/one.txt"), "mine");
    link(&home.join("pictures"), &w.at("me"));
    for n in 0..30 {
        write(&home.join(format!("cache/{n}.pdf")), &"mine".repeat(5000));
    }
    let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
    let is = |at: &str, what: &str| assert!(line(&ran.stdout, at).contains(what), "{}", ran.stdout);
    is("letters", "a folder doze does not know");
    is("pictures", "a link doze does not know");
    let many = line(&ran.stdout, "30 files doze does not know");
    assert!(many.contains("KB)") || many.contains("KiB)"), "{many}");
}

/// Somebody moved the engine's copies to another disk. Doze says so, and how to go on, before and after; and once that is
/// done it takes them off.
#[test]
fn an_engine_behind_a_link_says_what_to_do() {
    if !MAC {
        return;
    }
    for args in [
        &["--yes", "uninstall"][..],
        &["containers", "uninstall", "-y"],
    ] {
        let w = world(true, &[Part::Engine, Part::Files]);
        let at = w.sb.home().join("containers/engine");
        let to = w.at("it's a disk");
        std::fs::rename(&at, &to).unwrap();
        link(&at, &to);
        let said = format!("{} is a link to {}", at.display(), to.display());
        // Somebody's own beside it is not moved.
        write(&to.join("photos/one.jpg"), "mine");
        let quoted = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', r"'\''"));
        let (link, copy) = (quoted(&at), quoted(&to.join("0.1.11-abc")));
        let fix = format!("rm {link} && mkdir {link} && mv {copy} {link}");
        if args[0] == "--yes" {
            let ran = w.doze(NONE, &["uninstall", "--dry-run"]);
            assert!(ran.stdout.contains(&fix), "{}", ran.stdout);
        }
        let ran = w.doze(NONE, args);
        assert_ne!(ran.code, 0, "{}", ran.stdout);
        for said in [&said, &fix] {
            assert!(ran.stderr.contains(said), "{said}: {}", ran.stderr);
        }
        assert!(to.join("0.1.11-abc/doze-containerd").is_file());
        let does = Command::new("/bin/sh").args(["-c", &fix]).status();
        assert!(does.unwrap().success(), "{fix}");
        assert!(to.join("photos/one.jpg").is_file());
        let ran = w.doze(NONE, args);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(!w.has(Part::Engine));
    }
}

/// A backup whose file goes elsewhere (`--to`), or that has not begun its file yet, has nothing on the shelf. One that was
/// killed is in nobody's way.
#[test]
fn a_backup_that_goes_elsewhere_stops_the_uninstall() {
    for own in [true, false] {
        let w = world(own, &[Part::Files, Part::Data]);
        let home = w.sb.home();
        let copies = doze_os::copying::begin(&home).unwrap().unwrap();
        refused(&w, &["a backup or a restore is under way", "wait until"]);
        drop(copies);
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{own}: {}", ran.stderr);
        assert!(!home.exists(), "{own}: {}", ran.stdout);
    }
}

/// What a backup or a restore that is under way holds.
type Holds = fn(&Path) -> Box<dyn std::any::Any>;

const UNDER_WAY: [(&str, Holds); 3] = [
    ("a restore that begins", |home| {
        Box::new(shelf::alone(home, "shop").unwrap().unwrap())
    }),
    ("a restore that replaces", |home| {
        Box::new(restore(home, Path::new("/w/shop"), None))
    }),
    ("a backup", |home| {
        let dir = shelf::made(home, "shop").unwrap();
        Box::new(shelf::begin(&dir, "", "2026-01-01-000000").unwrap())
    }),
];

const ALL: [Part; 5] = [
    Part::Engine,
    Part::Names,
    Part::Files,
    Part::Data,
    Part::Program,
];

/// One that begins while the question waits: nothing at all is changed.
#[test]
fn a_copy_that_begins_during_the_question_stops_all_of_it() {
    for (what, begins) in UNDER_WAY {
        let mut w = World::new("asked", &ALL);
        let home = w.sb.home();
        let held = std::rc::Rc::new(std::cell::RefCell::new(None));
        let theirs = held.clone();
        w.host.at_question = Some(Box::new(move || {
            theirs.borrow_mut().get_or_insert_with(|| begins(&home));
        }));
        w.types(&["y", "delete"]);
        let ran = w.doze(TERMINAL, &["uninstall"]);
        assert_eq!(ran.code, 10, "{what}: {}", ran.stderr);
        assert!(ran.stderr.contains("nothing was changed"), "{what}");
        assert_eq!(w.left(), ALL, "{what}");
        assert_eq!(w.prompts(), 0, "{what}");
    }
}

/// One that begins while the password waits needs the engine and its volumes: those stay, with the files, and it is named.
#[test]
fn a_copy_that_begins_during_the_password_keeps_the_engine() {
    for data in [&[][..], &["--delete-data"]] {
        for (what, begins) in UNDER_WAY {
            let mut w = World::new("late", &ALL);
            write(&w.at("system/var/lib/doze-containers/volumes/db"), "volume");
            let (root, home) = (w.sb.root.clone(), w.sb.home());
            let held = std::rc::Rc::new(std::cell::RefCell::new(None));
            let theirs = held.clone();
            w.host.root = Some(Box::new(move |plan| {
                *theirs.borrow_mut() = Some(begins(&home));
                on_the_sandbox(&root, plan)
            }));
            let ran = w.doze(NONE, &[&["--yes", "uninstall"], data].concat());
            assert_eq!(ran.code, 10, "{what}: {}", ran.stderr);
            assert!(ran.stderr.contains("is still in use: a "), "{}", ran.stderr);
            let kept = [Part::Engine, Part::Files, Part::Data, Part::Program];
            assert_eq!(w.left(), kept, "{what}: {}", ran.stderr);
            assert!(w.at("system/var/lib/doze-containers/volumes/db").is_file());
        }
    }
}

/// A real `doze backup` or `doze restore` that is started meanwhile is refused, before it stops anything.
#[test]
fn no_copy_begins_while_doze_goes() {
    let mut w = World::new("refuses", &ALL);
    let (root, home) = (w.sb.root.clone(), w.sb.home());
    w.host.root = Some(Box::new(move |plan| {
        assert!(doze_os::copying::begin(&home).unwrap().is_none());
        on_the_sandbox(&root, plan)
    }));
    let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!w.sb.home().exists() && w.left().is_empty());
}

/// `DOZE_HOME` is a folder with the person's own home in it: nothing is deleted there, and the engine would go.
#[test]
fn a_restore_that_is_not_done_in_a_mixed_home_stops_the_uninstall() {
    let mut w = World::new("mixed", &[Part::Engine]);
    let home = w.sb.home();
    let person = home.join("me").display().to_string();
    w.host.env.insert("HOME".into(), person);
    // A person's own, which is no note.
    write(&home.join("restores/people.json"), "mine");
    drop(restore(&home, &w.at("shop"), None));
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 10, "{}{}", ran.stdout, ran.stderr);
    let said = "was stopped halfway, and its data is half replaced";
    assert!(ran.stderr.contains(said), "{}", ran.stderr);
    assert!(w.has(Part::Engine));
}

/// A link that somebody made to where their backups are, when nothing there reads as one: it is the only word of the place.
#[test]
fn a_link_to_backups_that_do_not_read_stays() {
    for (at, real) in [
        ("backups", true),
        ("backups/shop", true),
        ("backups", false),
    ] {
        let w = World::new("linked", &[Part::Files]);
        let home = w.sb.home();
        let disk = w.at("disk");
        if real {
            write(&disk.join("shop/2026-01-01-000000.tar"), "mine");
        }
        if at == "backups/shop" {
            backup(&home, "blog", "2026-01-01-000000");
        }
        link(&home.join(at), &disk);
        let ran = w.doze(NONE, &["--yes", "uninstall"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(is_there(&home.join(at)), "{at}: {}", ran.stdout);
        let leads = disk.display().to_string();
        assert!(
            line(&ran.stdout, "a link").contains(&leads),
            "{at}: {}",
            ran.stdout
        );
        let ran = w.doze(NONE, &["uninstall", "--delete-data", "--dry-run"]);
        assert!(ran.stdout.contains(&leads), "{at}: {}", ran.stdout);
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(!is_there(&home), "{at}: {}", ran.stdout);
        assert_eq!(ran.stdout.contains(&leads), real, "{at}: {}", ran.stdout);
        assert_eq!(disk.join("shop/2026-01-01-000000.tar").is_file(), real);
    }
}

/// A backup of a newer doze, or one that is damaged, is a backup all the same.
#[test]
fn a_backup_this_doze_cannot_read_is_said_to_be_one() {
    for own in [true, false] {
        let w = world(own, &[Part::Files]);
        let home = w.sb.home();
        let dir = shelf::made(&home, "shop").unwrap();
        let newer = shelf::begin(&dir, "", "2026-01-01-000000").unwrap();
        let newer_at = newer.path().to_owned();
        let manifest = Manifest {
            format: FORMAT + 1,
            ..Manifest::default()
        };
        newer.finish(&manifest).unwrap();
        let cut = backup(&home, "shop", "2026-01-02-000000");
        let half = std::fs::read(&cut).unwrap();
        std::fs::write(&cut, &half[..700]).unwrap();
        write(&dir.join("photos.tar"), "mine");
        let ran = w.doze(NONE, &["uninstall", "--delete-data", "--dry-run"]);
        for (at, why) in [(&newer_at, "made by a newer doze"), (&cut, "")] {
            let name = at.file_name().unwrap().to_str().unwrap();
            let said = line(&ran.stdout, name);
            for word in [
                "a backup doze cannot read",
                why,
                "the only copy of its data",
            ] {
                assert!(said.contains(word), "{word}: {said}");
            }
        }
        let photos = line(&ran.stdout, "photos.tar");
        assert!(photos.contains("a file doze does not know"), "{photos}");
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert_eq!(newer_at.is_file(), !own, "{}", ran.stdout);
    }
}

/// The engine is what copies volumes: `doze containers uninstall` looks for a copy too.
#[test]
fn the_engines_own_uninstall_waits_for_a_copy() {
    for (what, begins) in UNDER_WAY {
        let w = World::new("engine", &[Part::Engine]);
        let home = w.sb.home();
        // As `doze restore` does before all else.
        let copies = doze_os::copying::begin(&home).unwrap();
        let held = begins(&home);
        for more in [&[][..], &["--delete-data", "--force"], &["--dry-run"]] {
            let ran = w.doze(NONE, &[&["containers", "uninstall", "-y"], more].concat());
            assert_ne!(ran.code, 0, "{what}: {}", ran.stdout);
            assert!(ran.stderr.contains("nothing was removed"), "{}", ran.stderr);
            assert!(w.has(Part::Engine), "{what}");
        }
        drop((held, copies));
    }
}

/// One that begins while its password is waited for keeps the engine as well: a restore of a doze that does not know of the lock
/// by which this one keeps the others out.
#[test]
fn the_engines_own_uninstall_stops_for_a_copy_that_begins_during_the_password() {
    if MAC {
        return; // no password there
    }
    let mut w = World::new("engine", &[Part::Engine]);
    let (root, home) = (w.sb.root.clone(), w.sb.home());
    let held = std::rc::Rc::new(std::cell::RefCell::new(None));
    let theirs = held.clone();
    w.host.root = Some(Box::new(move |plan| {
        *theirs.borrow_mut() = shelf::alone(&home, "shop").unwrap();
        on_the_sandbox(&root, plan)
    }));
    let ran = w.doze(NONE, &["containers", "uninstall", "-y"]);
    assert_ne!(ran.code, 0, "{}", ran.stdout);
    assert!(
        ran.stderr.contains("is in use: the engine stays"),
        "{}",
        ran.stderr
    );
    assert!(w.has(Part::Engine));
    held.borrow_mut().take();
    let root = w.sb.root.clone();
    w.host.root = Some(Box::new(move |plan| on_the_sandbox(&root, plan)));
    let ran = w.doze(NONE, &["containers", "uninstall", "-y"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!w.has(Part::Engine));
}

/// The disk is full or read-only, or the folder of the locks is closed: that is what is said, and not that a backup runs.
#[test]
fn locks_that_cannot_be_written_are_said_to_be_that() {
    use std::os::unix::fs::PermissionsExt;
    for (mode, said) in [
        (0o500, "locks cannot be written to: nothing was changed"),
        (0o000, "whether a backup is under way cannot be told from "),
    ] {
        let w = world(true, &[Part::Files, Part::Data]);
        let locks = w.sb.home().join("locks");
        std::fs::create_dir_all(&locks).unwrap();
        let set = |mode| std::fs::set_permissions(&locks, PermissionsExt::from_mode(mode)).unwrap();
        set(mode);
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        set(0o700);
        assert_eq!(ran.code, 10, "{}", ran.stderr);
        for said in [said, "ermission denied"] {
            assert!(ran.stderr.contains(said), "{said}: {}", ran.stderr);
        }
        assert!(!ran.stderr.contains("is under way:"), "{}", ran.stderr);
        assert!(w.has(Part::Files) && w.has(Part::Data));
    }
}
