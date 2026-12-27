#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::*;
use crate::manifest::{Block, FORMAT, Manifest, Part};
use crate::written::Written;
use crate::{Place, copy};
use serde_json::json;

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A project's folder, which need not be there. With its drive on Windows, where `/p` is no whole path.
fn project() -> PathBuf {
    std::env::temp_dir().join("dz-note-project")
}

fn engine() -> Engine {
    Engine {
        socket: "/nonexistent".into(),
        docker: "/nonexistent".into(),
        who: "a test",
    }
}

/// A home where the folder of `app` holds `old`, a backup of that, and the note of a restore that begins.
fn begun(name: &str) -> (Home, PathBuf, Note) {
    let home = std::env::temp_dir().join(format!("dz-note-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let data = home.join("clusters").join("app");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("f"), "old").unwrap();
    let spots = vec![Spot {
        block: "app".into(),
        part: "data".into(),
        place: Place::Folder(data.clone()),
    }];
    let kept = home.join("kept.tar");
    let mut w = Written::begin(&kept).unwrap();
    let mut block = Block {
        name: "app".into(),
        parts: vec![Part {
            name: "data".into(),
            ..Part::default()
        }],
        ..Block::default()
    };
    copy::block(&engine(), &mut w, &mut block, &spots, &|| false).unwrap();
    w.finish(&Manifest {
        format: FORMAT,
        blocks: vec![block],
        ..Manifest::default()
    })
    .unwrap();
    let note = Note {
        project: project(),
        stack: "shop".into(),
        kept: Some(kept),
        spots,
        ..Note::default()
    };
    (Home(home), data, note)
}

fn strike(home: &Path, its: impl Fn(&Spot) -> bool) -> Result<(), String> {
    given_up::given_up(home, its)?.done()
}

fn its(s: &Spot) -> bool {
    s.block == "app"
}

#[test]
fn one_cut_short_is_put_back_by_whoever_comes_first() {
    let (home, data, note) = begun("cut");
    let home = &home.0;
    assert_eq!(barring(home, its), None);
    let held = Held::begin(home, "1", note.clone()).unwrap();
    assert!(matches!(barring(home, its), Some(Barred::Busy(_))));
    assert!(barring(home, |s| s.block == "db").is_none());
    std::fs::write(data.join("f"), "half new").unwrap();
    // While the one who restores lives, nobody touches it.
    assert!(finish(home, &engine(), |_| true, &mut |_| {}).is_empty());
    assert_eq!(std::fs::read_to_string(data.join("f")).unwrap(), "half new");
    // Killed: the lock goes, the note stays.
    drop(held);
    let Some(Barred::CutShort(why)) = barring(home, its) else {
        panic!("not barred")
    };
    for way in ["--undo", "--from <backup>", "doze reset app"] {
        assert!(why.contains(way), "{way}: {why}");
    }
    assert!(finish(home, &engine(), |_| false, &mut |_| {}).is_empty());
    let mut said = Vec::new();
    let done = finish(home, &engine(), |_| true, &mut |s| said.push(s));
    let written = Note {
        format: FORMAT,
        ..note.clone()
    };
    assert_eq!(done, [Ok(written)]);
    assert_eq!(said.len(), 1);
    assert_eq!(std::fs::read_to_string(data.join("f")).unwrap(), "old");
    assert_eq!(barring(home, its), None);
    assert!(!note.kept.unwrap().exists());
}

#[test]
fn what_cannot_be_put_back_stays_barred() {
    let (home, _, note) = begun("lost");
    let home = &home.0;
    drop(Held::begin(home, "1", note.clone()).unwrap());
    std::fs::remove_file(note.kept.as_ref().unwrap()).unwrap();
    let done = finish(home, &engine(), |_| true, &mut |_| {});
    assert!(
        done[0]
            .as_ref()
            .unwrap_err()
            .why
            .contains("could not be put back")
    );
    assert!(barring(home, its).is_some());
    // Until a person gives it up: then nothing is in the way, and nothing comes back later.
    strike(home, |s| s.block == "db").unwrap();
    assert!(barring(home, its).is_some(), "another block's");
    strike(home, its).unwrap();
    assert_eq!(barring(home, its), None);
    assert!(all(home).is_empty());
}

#[test]
fn what_is_given_up_is_no_longer_put_back_and_the_rest_is() {
    let (home, data, mut note) = begun("strike");
    let home = &home.0;
    let other = home.join("clusters").join("other");
    note.spots.push(Spot {
        block: "other".into(),
        part: "data".into(),
        place: Place::Folder(other.clone()),
    });
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("new"), "after a reset").unwrap();
    let held = Held::begin(home, "1", note).unwrap();
    assert!(
        strike(home, |s| s.block == "other").is_err(),
        "it is at work"
    );
    drop(held);
    strike(home, |s| s.block == "other").unwrap();
    std::fs::write(data.join("f"), "half").unwrap();
    assert!(finish(home, &engine(), |_| true, &mut |_| {})[0].is_ok());
    assert_eq!(std::fs::read_to_string(data.join("f")).unwrap(), "old");
    assert!(other.join("new").exists());
}

#[test]
fn one_with_no_old_data_waits_for_a_person() {
    let (home, _, note) = begun("none");
    let home = &home.0;
    let note = Note { kept: None, ..note };
    drop(Held::begin(home, "1", note).unwrap());
    let done = finish(home, &engine(), |_| true, &mut |_| {});
    assert!(done[0].as_ref().unwrap_err().why.contains("doze reset app"));
    let Some(Barred::CutShort(why)) = barring(home, its) else {
        panic!("not barred")
    };
    assert!(!why.contains("--undo"), "{why}");
}

/// Another backup over data whose old one is given up: one note says what is so, whenever it is cut short.
#[test]
fn a_restore_over_what_was_given_up_takes_its_place() {
    let (home, _, note) = begun("over");
    let home = &home.0;
    drop(Held::begin(home, "1", note.clone()).unwrap());
    let over = Held::begin(home, "2", Note { kept: None, ..note }).unwrap();
    assert_eq!(all(home).len(), 2);
    let over = over.takes_over().unwrap();
    assert_eq!(all(home).len(), 1);
    assert!(matches!(barring(home, its), Some(Barred::Busy(_))));
    drop(over);
    assert!(matches!(barring(home, its), Some(Barred::CutShort(_))));
}

/// Refused, it leaves no note of its own: that one says that there is no older data, and the other knows better.
/// Killed between its own note, which knows of no older data, and the end of the one before, which does.
#[test]
fn old_data_that_is_put_back_is_barred_by_no_later_note() {
    let (home, data, note) = begun("later");
    let home = &home.0;
    drop(Held::begin(home, "1", note.clone()).unwrap());
    std::fs::write(data.join("f"), "half").unwrap();
    let other = Spot {
        block: "db".into(),
        part: "data".into(),
        place: Place::Folder(home.join("clusters").join("db")),
    };
    let mut over = Note { kept: None, ..note };
    over.spots.push(other);
    drop(Held::begin(home, "2", over).unwrap());
    let done = finish(home, &engine(), |_| true, &mut |_| {});
    assert!(done[0].is_ok(), "{done:?}");
    assert_eq!(std::fs::read_to_string(data.join("f")).unwrap(), "old");
    assert_eq!(barring(home, its), None);
    // Of the other place nobody knew an older state.
    assert!(barring(home, |s| s.block == "db").is_some());
}

#[test]
fn a_restore_that_may_not_take_over_leaves_no_note() {
    let (home, _, note) = begun("notover");
    let home = &home.0;
    let kept = note.kept.clone();
    let older = Held::begin(home, "1", note.clone()).unwrap();
    let over = Held::begin(home, "2", Note { kept: None, ..note }).unwrap();
    assert!(over.takes_over().unwrap_err().contains("being replaced"));
    drop(older);
    let left = readable(home);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].1.kept, kept);
    assert!(matches!(barring(home, its), Some(Barred::CutShort(why)) if why.contains("--undo")));
}

/// One of two notes about a place cannot be written: both are as they were, whichever comes first.
#[test]
fn what_cannot_be_given_up_whole_is_not_given_up_in_part() {
    let (home, _, mut note) = begun("part");
    let home = &home.0;
    drop(Held::begin(home, "1", note.clone()).unwrap());
    note.spots.push(Spot {
        block: "other".into(),
        part: "data".into(),
        place: Place::Folder(home.join("clusters").join("other")),
    });
    let second = Held::begin(home, "2", note).unwrap();
    let new = second.path.with_extension("new");
    drop(second);
    // The place of the file it is written to first is taken.
    std::fs::create_dir_all(new.join("x")).unwrap();
    let before = readable(home);
    assert!(strike(home, its).is_err());
    assert_eq!(readable(home), before);
    std::fs::remove_dir_all(&new).unwrap();
    strike(home, its).unwrap();
    assert_eq!(readable(home).len(), 1);
}

/// Who looks is not in the way of who looks, nor of who comes to put the old data back.
#[test]
fn any_number_may_look_at_a_note_that_nobody_holds() {
    let (home, data, note) = begun("looks");
    let home = &home.0;
    drop(Held::begin(home, "1", note).unwrap());
    let looks = || {
        for _ in 0..2000 {
            let is = barring(home, its);
            assert!(!matches!(is, Some(Barred::Busy(_))), "{is:?}");
        }
    };
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(looks);
        }
    });
    std::fs::write(data.join("f"), "half").unwrap();
    let over = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                while !over.load(std::sync::atomic::Ordering::SeqCst) {
                    let _ = barring(home, its);
                }
            });
        }
        let done = finish(home, &engine(), |_| true, &mut |_| {});
        over.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(matches!(done.as_slice(), [Ok(_)]), "{done:?}");
    });
    assert_eq!(std::fs::read_to_string(data.join("f")).unwrap(), "old");
}

/// Whoever is barred hears which process it is, and how it ends.
#[cfg(unix)]
#[test]
fn who_is_at_work_is_named() {
    let (home, _, note) = begun("who");
    let home = &home.0;
    let held = Held::begin(home, "1", note).unwrap();
    let pid = std::process::id();
    let Some(Barred::Busy(why)) = barring(home, its) else {
        panic!("not busy")
    };
    let end = format!("`kill -9 {pid}` ends it, and the old data is put back");
    assert!(
        why.contains(&format!("pid {pid}")) && why.contains(&end),
        "{why}"
    );
    let named = busy(home, |_| true).unwrap();
    assert!(
        named.starts_with("the data of app is being replaced"),
        "{named}"
    );
    assert!(!putting_back(home, |_| true));
    held.held.say(&Doing::PutsBack.mine()).unwrap();
    let named = busy(home, |_| true).unwrap();
    let says = format!("doze, pid {pid}, is {} of app: wait", crate::PUTTING_BACK);
    assert!(named.starts_with(&says), "{named}");
    assert!(putting_back(home, |_| true) && !putting_back(home, |_| false));
    drop(held);
    assert!(!putting_back(home, |_| true));
    assert_eq!(busy(home, |_| true), None);
}

/// The home is where its notes are, by whatever path.
#[test]
fn a_home_that_was_moved_has_its_notes_with_it() {
    let (home, _, note) = begun("moves");
    drop(Held::begin(&home.0, "1", note.clone()).unwrap());
    let to = Home(home.0.with_extension("to"));
    let _ = std::fs::remove_dir_all(&to.0);
    std::fs::rename(&home.0, &to.0).unwrap();
    let data = to.0.join("clusters").join("app");
    let there = |s: &Spot| s.place == Place::Folder(data.clone());
    assert!(barring(&to.0, there).is_some());
    std::fs::write(data.join("f"), "half").unwrap();
    assert!(finish(&to.0, &engine(), |_| true, &mut |_| {})[0].is_ok());
    assert_eq!(std::fs::read_to_string(data.join("f")).unwrap(), "old");
}

#[test]
fn a_note_that_does_not_read_bars_everything_and_names_itself() {
    let (home, _, _) = begun("unread");
    let home = &home.0;
    std::fs::create_dir_all(home.join("restores")).unwrap();
    let at = home.join("restores").join("1.json");
    for (text, why) in [("{", "EOF"), (r#"{"format": 2}"#, "newer doze")] {
        std::fs::write(&at, text).unwrap();
        let Some(Barred::Unread(said)) = barring(home, |_| false) else {
            panic!("{text} counts as none")
        };
        assert!(said.contains(why) && said.contains("1.json"), "{said}");
        assert!(kept(home).is_none());
    }
}

/// What a note whose folder could not be flushed says: never that all is in place, unless it is.
#[test]
fn a_note_that_cannot_be_written_is_as_it_was_before() {
    let (home, _, note) = begun("unwritten");
    let home = &home.0;
    let mut held = Held::begin(home, "1", note).unwrap();
    // The place of the file it is written to first is taken.
    let new = held.path.with_extension("new");
    std::fs::create_dir_all(new.join("x")).unwrap();
    assert!(held.placed(BTreeMap::new()).is_err());
    assert!(!held.note.placed && matches!(barring(home, its), Some(Barred::Busy(_))));
    std::fs::remove_dir_all(&new).unwrap();
    held.placed(BTreeMap::new()).unwrap();
    assert_eq!(barring(home, its), None);
}

#[test]
fn a_restore_whose_note_cannot_be_written_leaves_none() {
    let (home, _, note) = begun("unbegun");
    let dir = home.0.join("restores");
    let name = format!("1-{}.new", std::process::id());
    std::fs::create_dir_all(dir.join(name).join("x")).unwrap();
    assert!(Held::begin(&home.0, "1", note).is_err());
    assert!(all(&home.0).is_empty() && barring(&home.0, its).is_none());
}

#[test]
fn once_placed_the_new_data_stays_and_the_project_hears() {
    let (home, data, note) = begun("placed");
    let home = &home.0;
    let mut held = Held::begin(home, "1", note).unwrap();
    std::fs::write(data.join("f"), "new").unwrap();
    let tasks = BTreeMap::from([("migrate".to_owned(), json!({"result": "done"}))]);
    held.placed(tasks.clone()).unwrap();
    assert_eq!(barring(home, its), None);
    assert!(finish(home, &engine(), |_| true, &mut |_| {}).is_empty());
    assert_eq!(std::fs::read_to_string(data.join("f")).unwrap(), "new");
    take_placed(home, &project().join("other"), |_| panic!("not its"));
    let not = take_placed(home, &project(), |_| Err("the disk is full".into()));
    assert!(not[0].contains("the disk is full"));
    let mut heard = Vec::new();
    for _ in 0..2 {
        take_placed(home, &project(), |n| {
            heard.push(n.tasks.clone());
            Ok(())
        });
    }
    assert_eq!(heard, [tasks]);
}

/// Its folder comes as the system has it, and doze's home as somebody wrote it.
#[test]
fn a_project_in_dozes_home_hears_too() {
    let (home, _, mut note) = begun("within");
    let home = &home.0;
    let at = home.join("p");
    std::fs::create_dir_all(&at).unwrap();
    let at = std::fs::canonicalize(&at).unwrap();
    note.project.clone_from(&at);
    let mut held = Held::begin(home, "1", note).unwrap();
    held.placed(BTreeMap::new()).unwrap();
    let mut heard = 0;
    take_placed(home, &at, |_| {
        heard += 1;
        Ok(())
    });
    assert_eq!(heard, 1);
}

/// The old data has to be whole before anything of what is there now goes: a place that is emptied for it cannot be had back.
#[test]
fn old_data_that_was_damaged_replaces_nothing() {
    let (home, data, mut note) = begun("damaged");
    let home = &home.0;
    let two = home.join("clusters").join("two");
    std::fs::create_dir_all(&two).unwrap();
    std::fs::write(two.join("f"), "old").unwrap();
    note.spots.push(Spot {
        block: "app".into(),
        part: "two".into(),
        place: Place::Folder(two.clone()),
    });
    let kept = home.join("both.tar");
    let mut w = Written::begin(&kept).unwrap();
    let part = |name: &str| Part {
        name: name.into(),
        ..Part::default()
    };
    let mut block = Block {
        name: "app".into(),
        parts: vec![part("data"), part("two")],
        ..Block::default()
    };
    copy::block(&engine(), &mut w, &mut block, &note.spots, &|| false).unwrap();
    // What is on the disk is no longer what was written.
    block.parts[1].sha256 = "0".repeat(64);
    w.finish(&Manifest {
        format: FORMAT,
        blocks: vec![block],
        ..Manifest::default()
    })
    .unwrap();
    note.kept = Some(kept.clone());
    drop(Held::begin(home, "1", note).unwrap());
    for at in [&data, &two] {
        std::fs::write(at.join("f"), "half new").unwrap();
    }
    let done = finish(home, &engine(), |_| true, &mut |_| {});
    assert!(done[0].is_err());
    for at in [&data, &two] {
        assert_eq!(std::fs::read_to_string(at.join("f")).unwrap(), "half new");
    }
    assert!(kept.exists() && barring(home, its).is_some());
}
