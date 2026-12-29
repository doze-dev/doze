//! Which old state folder a project's data is under, after its folder was moved ([`doze_projects::moved`]).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[cfg(unix)]
use doze_projects::moved::is_anothers_now;
use doze_projects::moved::{Here, How, all_before, left, note_folder, note_left, ran_here};
use doze_projects::{StackKey, update};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

/// A project in `at` that ran as `stack`, and kept something for `block`. `old`: by a doze that did not note the folder.
fn ran(home: &Path, at: &Path, stack: &str, block: &str, old: bool) -> PathBuf {
    std::fs::create_dir_all(at).unwrap();
    let config = at.join("doze.hcl");
    std::fs::write(&config, "").unwrap();
    let dir = StackKey::for_config(home, &config).dir().to_owned();
    std::fs::create_dir_all(dir.join("clusters").join(block)).unwrap();
    std::fs::write(dir.join("clusters").join(block).join("file"), "x").unwrap();
    update(&dir, |p| {
        p.config = config.to_string_lossy().into_owned();
        p.name = stack.into();
        p.last_up = Some(OffsetDateTime::UNIX_EPOCH);
        if !old {
            note_folder(p, &config);
        }
    })
    .unwrap();
    dir
}

fn look(home: &Path, at: &Path, stack: &str, blocks: &[&str]) -> Option<(PathBuf, How)> {
    let config = at.join("doze.hcl");
    let key = StackKey::for_config(home, &config);
    let blocks: Vec<String> = blocks.iter().map(|b| (*b).to_owned()).collect();
    let here = Here {
        dir: key.dir(),
        config: &config,
        stack,
        blocks: &blocks,
    };
    let first = all_before(home, here).into_iter().next();
    first.map(|(p, how)| (p.dir().to_owned(), how))
}

#[test]
fn a_folder_is_known_by_its_name_or_its_blocks_where_its_number_was_never_noted() {
    let t = tempfile::tempdir().unwrap();
    let (home, a, b) = (
        t.path().join("home"),
        t.path().join("a"),
        t.path().join("b"),
    );
    let dir = ran(&home, &a, "a", "db", true);
    std::fs::rename(&a, &b).unwrap();
    assert_eq!(look(&home, &b, "a", &[]), Some((dir.clone(), How::Named)));
    assert_eq!(
        look(&home, &b, "b", &["db", "web"]),
        Some((dir.clone(), How::Perhaps))
    );
    assert_eq!(look(&home, &b, "b", &["web"]), None, "another project");
    // Without data there is nothing to ask about; a mark that a block was set up is none.
    std::fs::rename(
        dir.join("clusters/db/file"),
        dir.join("clusters/db/.doze-setup"),
    )
    .unwrap();
    assert_eq!(look(&home, &b, "a", &["db"]), None);
}

/// Started by `doze run` or `wake` alone, nothing noted when it was up: what it has is data all the same, there and here.
#[test]
fn one_that_was_never_up_has_its_data_too() {
    let t = tempfile::tempdir().unwrap();
    let (home, a, b) = (
        t.path().join("home"),
        t.path().join("a"),
        t.path().join("b"),
    );
    let dir = ran(&home, &a, "a", "db", true);
    update(&dir, |p| p.last_up = None).unwrap();
    assert!(ran_here(&dir));
    std::fs::rename(&a, &b).unwrap();
    assert_eq!(look(&home, &b, "a", &[]), Some((dir, How::Named)));
}

/// Folder and stack were renamed together, and the folder went to another disk, where it has another number. On the same disk
/// it would have kept it: that is another project, which is deleted.
#[cfg(unix)]
#[test]
fn one_that_went_to_another_disk_is_known_by_its_blocks() {
    let t = tempfile::tempdir().unwrap();
    let (home, a, b) = (
        t.path().join("home"),
        t.path().join("a"),
        t.path().join("b"),
    );
    let dir = ran(&home, &a, "a", "db", false);
    std::fs::create_dir(&b).unwrap();
    std::fs::write(b.join("doze.hcl"), "").unwrap();
    std::fs::remove_dir_all(&a).unwrap();
    assert_eq!(look(&home, &b, "b", &["db"]), None);
    let disks = ["/Volumes", "/mnt"];
    let disks = disks.into_iter().find(|d| Path::new(d).is_dir()).unwrap();
    update(&dir, |p| {
        p.config = format!("{disks}/dzd-no-such-disk/a/doze.hcl");
    })
    .unwrap();
    assert_eq!(look(&home, &b, "b", &["db"]), Some((dir, How::Perhaps)));
    assert_eq!(look(&home, &b, "b", &["web"]), None);
}

/// Of a container doze has only notes there. Its data is in the engine, called after the stack: where the folder is only a guess,
/// it is missed by a stack of another name alone. Of this very project the notes count.
#[cfg(unix)]
#[test]
fn notes_on_a_container_count_for_this_project_and_for_a_stack_of_another_name() {
    let t = tempfile::tempdir().unwrap();
    let (home, a, b) = (
        t.path().join("home"),
        t.path().join("a"),
        t.path().join("b"),
    );
    let dir = ran(&home, &a, "shop", "db", false);
    std::fs::remove_file(dir.join("clusters/db/file")).unwrap();
    for note in doze_projects::moved::NOTES {
        std::fs::write(dir.join("clusters/db").join(note), "{}").unwrap();
    }
    std::fs::write(dir.join("clusters/db/first-start.json.bad"), "{").unwrap();
    std::fs::rename(&a, &b).unwrap();
    assert_eq!(
        look(&home, &b, "shop", &["db"]),
        Some((dir.clone(), How::Moved))
    );
    update(&dir, |p| p.extra.clear()).unwrap();
    assert_eq!(
        look(&home, &b, "shop", &["db"]),
        None,
        "a guess by its name"
    );
    assert_eq!(look(&home, &b, "b", &["db"]), Some((dir, How::Perhaps)));
}

#[cfg(unix)]
#[test]
fn a_folder_that_was_moved_is_known_even_when_another_took_its_place() {
    let t = tempfile::tempdir().unwrap();
    let (home, a, b) = (
        t.path().join("home"),
        t.path().join("a"),
        t.path().join("b"),
    );
    let dir = ran(&home, &a, "a", "db", false);
    std::fs::rename(&a, &b).unwrap();
    std::fs::create_dir(&a).unwrap();
    std::fs::write(a.join("doze.hcl"), "").unwrap();
    assert_eq!(look(&home, &b, "b", &["other"]), Some((dir, How::Moved)));
}

/// Each step a folder in `a`'s place starts; whose data it is said to be to the one that was renamed to `b` first.
#[cfg(unix)]
#[test]
fn a_folder_whose_place_and_data_another_took_is_still_known() {
    let t = tempfile::tempdir().unwrap();
    let (home, a, b) = (
        t.path().join("home"),
        t.path().join("a"),
        t.path().join("b"),
    );
    let dir = ran(&home, &a, "a", "db", false);
    std::fs::rename(&a, &b).unwrap();
    let see = |at: &Path, how: Option<How>| {
        let found = look(&home, at, "b", &["db"]);
        assert_eq!(found, how.map(|how| (dir.clone(), how)));
    };
    see(&b, Some(How::Moved));
    // The first clone there, and many after it. Each is kept: one that is made within milliseconds of a deleted one may get its
    // number and its time on Linux.
    for n in 0..40 {
        if n > 0 {
            std::fs::rename(&a, t.path().join(format!("clone{n}"))).unwrap();
        }
        ran(&home, &a, "a", "db", false);
        see(&b, Some(How::Used));
        let own = look(&home, &a, "a", &["db"]);
        assert_eq!(own, None, "nothing is asked in the place itself");
    }
    let p = || doze_projects::load(&dir).unwrap().unwrap();
    let kept: Vec<String> =
        serde_json::from_slice(p().extra["earlier_folder_ids"].bytes()).unwrap();
    assert_eq!(kept.len(), 32, "it does not grow for ever");
    // The renamed one is back: it is of that folder now, and of the other before.
    let c = t.path().join("c");
    std::fs::rename(&a, &c).unwrap();
    std::fs::rename(&b, &a).unwrap();
    let config = a.join("doze.hcl");
    update(&dir, |p| note_folder(p, &config)).unwrap();
    see(&c, Some(How::Used));
    assert!(is_anothers_now(&p(), &c.join("doze.hcl")) && !is_anothers_now(&p(), &config));
}

#[test]
fn a_copy_is_one_and_what_was_left_is_noted() {
    let t = tempfile::tempdir().unwrap();
    let (home, a, b) = (
        t.path().join("home"),
        t.path().join("a"),
        t.path().join("b"),
    );
    let dir = ran(&home, &a, "shop", "db", false);
    std::fs::create_dir(&b).unwrap();
    std::fs::write(b.join("doze.hcl"), "").unwrap();
    assert_eq!(
        look(&home, &b, "shop", &["db"]),
        Some((dir.clone(), How::Copied))
    );
    assert_eq!(look(&home, &b, "mine", &["db"]), None);
    let here = StackKey::for_config(&home, &b.join("doze.hcl"));
    update(here.dir(), |p| note_left(p, &dir)).unwrap();
    assert!(left(here.dir(), &dir) && !ran_here(here.dir()));
}

/// The name of a state folder says whose it was only where doze gave it.
#[test]
fn a_name_that_a_person_gave_says_nothing_of_the_folder() {
    let t = tempfile::tempdir().unwrap();
    for (slug, says) in [
        ("v1-0123abcd", Some("v1")),
        ("shop-test", None),
        ("shop-0123ABCD", None),
        ("shop", None),
    ] {
        let dir = t.path().join("projects").join(slug);
        update(&dir, |p| p.config = "/code/current/doze.hcl".into()).unwrap();
        let p = doze_projects::load(&dir).unwrap().unwrap();
        assert_eq!(doze_projects::moved::led_to(&p).as_deref(), says, "{slug}");
    }
}
