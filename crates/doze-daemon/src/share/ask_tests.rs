//! The join table: whose part a record is, and which number is given.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::share::store::Shared;
use std::path::PathBuf;

struct Folders(PathBuf);

impl Folders {
    fn new(tag: &str) -> Folders {
        let dir = std::env::temp_dir().join(format!("dzd-ask-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folders(dir)
    }

    fn make(&self, name: &str) -> String {
        std::fs::create_dir_all(self.0.join(name)).unwrap();
        self.path(name)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn room(numbers: Option<u32>) -> Room<'static> {
    Room {
        container: "db",
        numbers,
    }
}

fn ask(users: &mut Users, numbers: Option<u32>, stack: &str, dir: &str) -> Result<Record, String> {
    let n = users.values().map(|s| s.parts.len()).sum::<usize>() + 1;
    users.entry("db".into()).or_insert_with(|| Shared {
        image: "db:1".into(),
        ..Shared::default()
    });
    let password = || Ok(format!("p{n}"));
    join(users, room(numbers), Asker { stack, dir }, password).map(|r| r.clone())
}

#[test]
fn a_new_stack_gets_its_own_and_the_same_again() {
    let f = Folders::new("new");
    let (shop, blog) = (f.make("shop"), f.make("blog"));
    let mut users = Users::new();
    let one = ask(&mut users, Some(15), "shop", &shop).unwrap();
    assert_eq!((one.number, one.password.as_str()), (1, "p1"));
    assert_eq!(one.phase, Phase::Wanted);
    let two = ask(&mut users, Some(15), "blog", &blog).unwrap();
    assert_eq!((two.number, two.password.as_str()), (2, "p2"));
    assert_eq!(ask(&mut users, Some(15), "shop", &shop).unwrap(), one);
    assert_eq!(users["db"].parts.len(), 2);
}

#[test]
fn a_project_that_was_moved_keeps_its_part() {
    let f = Folders::new("moved");
    let old = f.make("old");
    let mut users = Users::new();
    let one = ask(&mut users, None, "shop", &old).unwrap();
    std::fs::rename(&old, f.path("new")).unwrap();
    let now = ask(&mut users, None, "shop", &f.path("new")).unwrap();
    assert_eq!(
        now,
        Record {
            dir: f.path("new"),
            ..one
        }
    );
}

#[test]
fn one_name_in_two_folders_is_refused_with_what_to_change() {
    let f = Folders::new("two");
    let (a, b) = (f.make("a"), f.make("b"));
    let mut users = Users::new();
    ask(&mut users, None, "shop", &a).unwrap();
    let before = users.clone();
    let why = ask(&mut users, None, "shop", &b).unwrap_err();
    assert!(
        why.contains(&a) && why.contains("Set another stack = "),
        "{why}"
    );
    assert_eq!(users, before);
}

#[cfg(unix)]
#[test]
fn a_link_to_the_same_folder_is_the_same_project() {
    let f = Folders::new("link");
    let a = f.make("a");
    std::os::unix::fs::symlink(&a, f.path("b")).unwrap();
    let mut users = Users::new();
    let one = ask(&mut users, None, "shop", &a).unwrap();
    assert_eq!(ask(&mut users, None, "shop", &f.path("b")).unwrap(), one);
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_looked_at_may_be_there() {
    use std::os::unix::fs::PermissionsExt;
    let f = Folders::new("shut");
    let (inner, b) = (f.make("shut/a"), f.make("b"));
    let mut users = Users::new();
    ask(&mut users, None, "shop", &inner).unwrap();
    let shut = |mode| {
        std::fs::set_permissions(f.path("shut"), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    shut(0o000);
    // Root looks everywhere.
    let looks = Path::new(&inner).try_exists().is_ok();
    let got = ask(&mut users, None, "shop", &b);
    shut(0o755);
    if !looks {
        assert!(got.unwrap_err().contains("cannot be looked at now"));
    }
}

#[test]
fn a_disk_that_is_not_plugged_in_is_not_a_project_that_is_gone() {
    let there =
        |dirs: &'static [&'static str]| move |p: &Path| dirs.iter().any(|d| Path::new(d) == p);
    let cases: [(&str, &'static [&'static str], bool); 9] = [
        ("/Volumes/Work/shop", &["/", "/Volumes"], true),
        (
            "/Volumes/Work/shop",
            &["/", "/Volumes", "/Volumes/Work"],
            false,
        ),
        ("/mnt/work/shop", &["/", "/mnt"], true),
        ("/media/ann/work/shop", &["/", "/media", "/media/ann"], true),
        ("/media/ann/work/shop", &["/", "/media"], true),
        (
            "/run/media/ann/work/shop",
            &["/", "/run", "/run/media", "/run/media/ann"],
            true,
        ),
        ("/home/ann/shop", &["/", "/home", "/home/ann"], false),
        ("/home/ann/code/shop", &["/", "/home"], false),
        ("/home/ann/shop", &[], true),
    ];
    for (dir, dirs, want) in cases {
        assert_eq!(
            away(Path::new(dir), &there(dirs)),
            want,
            "{dir} with {dirs:?}"
        );
    }
}

#[test]
fn numbers_are_the_lowest_free_and_run_out_with_a_clear_sentence() {
    let f = Folders::new("numbers");
    let mut users = Users::new();
    for (i, s) in ["a", "b", "c"].iter().enumerate() {
        let r = ask(&mut users, Some(3), s, &f.make(s)).unwrap();
        assert_eq!(usize::try_from(r.number).unwrap(), i + 1);
    }
    let before = users.clone();
    let why = ask(&mut users, Some(3), "d", &f.make("d")).unwrap_err();
    for says in [
        "the shared db:1 has room for 3 projects",
        "a, b, c",
        "a container of its own",
    ] {
        assert!(why.contains(says), "{says}: {why}");
    }
    assert_eq!(users, before);
    // One that is known asks for no number.
    assert_eq!(
        ask(&mut users, Some(3), "a", &f.path("a")).unwrap().number,
        1
    );
    // One given back is the next one given.
    users
        .get_mut("db")
        .unwrap()
        .parts
        .retain(|r| r.stack != "b");
    assert_eq!(
        ask(&mut users, Some(3), "d", &f.path("d")).unwrap().number,
        2
    );
}

/// `numbers` made smaller takes nothing from anybody, and gives none above it.
#[test]
fn a_lower_limit_leaves_the_parts_above_it() {
    let f = Folders::new("lower");
    let mut users = Users::new();
    for s in ["a", "b", "c"] {
        ask(&mut users, Some(15), s, &f.make(s)).unwrap();
    }
    assert_eq!(
        ask(&mut users, Some(2), "c", &f.path("c")).unwrap().number,
        3
    );
    ask(&mut users, Some(2), "d", &f.make("d")).unwrap_err();
    users
        .get_mut("db")
        .unwrap()
        .parts
        .retain(|r| r.stack != "a");
    assert_eq!(
        ask(&mut users, Some(2), "d", &f.path("d")).unwrap().number,
        1
    );
    assert_eq!(users["db"].parts.len(), 3);
}

#[test]
fn a_part_is_its_own_stacks_alone() {
    let f = Folders::new("own");
    let (a, b) = (f.make("a"), f.make("b"));
    let mut users = Users::new();
    ask(&mut users, None, "shop", &a).unwrap();
    let who = |stack, dir| Asker { stack, dir };
    assert_eq!(own(&users, "db", who("shop", &a)).unwrap().number, 1);
    assert!(own(&users, "db", who("shop", &b)).is_err());
    assert!(
        own(&users, "db", who("blog", &b))
            .unwrap_err()
            .contains("blog has nothing")
    );
    assert!(own(&users, "other", who("shop", &a)).is_err());
}

#[test]
fn who_asks_must_have_a_label_and_a_whole_path() {
    let f = Folders::new("who");
    let mut users = Users::new();
    ask(&mut users, None, "a;b", &f.make("a")).unwrap_err();
    ask(&mut users, None, "shop", "code/shop").unwrap_err();
    assert!(users.values().all(|s| s.parts.is_empty()), "{users:?}");
}

/// A folder on a disk that is not plugged in keeps its part: nobody else comes in on its name.
#[cfg(unix)]
#[test]
fn a_part_on_a_disk_that_is_away_is_not_taken_over() {
    let f = Folders::new("disk");
    let disks = ["/Volumes", "/mnt"];
    let disks = disks.into_iter().find(|d| Path::new(d).is_dir()).unwrap();
    let gone = format!("{disks}/dzd-no-such-disk/shop");
    let mut users = Users::new();
    ask(&mut users, None, "shop", &gone).unwrap();
    let e = ask(&mut users, None, "shop", &f.make("shop")).unwrap_err();
    assert!(e.contains("its disk may not be plugged in"), "{e}");
    assert_eq!(users["db"].parts[0].dir, gone);
}
