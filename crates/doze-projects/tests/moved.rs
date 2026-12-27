//! Which old state folder a project's data is under, after its folder was moved ([`doze_projects::moved`]).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use doze_projects::moved::{Here, How, before, left, note_folder, note_left, ran_here};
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
    before(home, here).map(|(p, how)| (p.dir().to_owned(), how))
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
    assert_eq!(look(&home, &b, "a", &[]), Some((dir.clone(), How::Moved)));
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
