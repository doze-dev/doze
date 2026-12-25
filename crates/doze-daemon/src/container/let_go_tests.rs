//! A person lets go of a project whose folder has no doze.hcl: its container is this one's then, and only then.
#![allow(clippy::unwrap_used, clippy::panic)]

use super::super::reset_tests::*;
use super::*;
use std::path::Path;

/// `first` made shop's db and is on a branch without doze.hcl; the same stack in `second`.
fn scene(s: &Scratch) -> Config {
    let first = s.0.join("first");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::write(first.join("README.md"), "").unwrap();
    doze_projects::update(&s.0.join("home/projects/first"), |r| {
        r.config = first.join("doze.hcl").to_string_lossy().into_owned();
        r.name = "shop".into();
    })
    .unwrap();
    std::fs::create_dir_all(s.0.join("home/projects/first/clusters/db")).unwrap();
    std::fs::create_dir_all(s.0.join("second")).unwrap();
    std::fs::write(s.0.join("second/doze.hcl"), DB).unwrap();
    config(&s.0)
}

fn config(dir: &Path) -> Config {
    let path = dir.join("second/doze.hcl").to_string_lossy().into_owned();
    let home = dir.join("home").to_string_lossy().into_owned();
    let env = std::collections::BTreeMap::from([("DOZE_HOME".to_owned(), home)]);
    crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(DB, &path, o, false)
    })
    .unwrap()
}

#[test]
fn a_yes_makes_it_this_projects_until_the_file_is_back() {
    let s = Scratch::new("letgo");
    let cfg = scene(&s);
    let names = ["db".to_owned()];
    let all = held(&cfg, &names, Asked::Start);
    let [one] = all.as_slice() else {
        panic!("{all:?}");
    };
    assert_eq!(
        (&*one.block, &*one.container, one.runs),
        ("db", "shop-db", None)
    );
    let folder = s.0.join("first").canonicalize().unwrap();
    assert!(
        one.said.starts_with("shop's folder ") && one.said.ends_with("/first has no doze.hcl now")
    );
    assert!(held(&cfg, &["web".to_owned()], Asked::Start).is_empty());
    // Its file comes back while the question is open: a yes is not to that.
    std::fs::write(folder.join("doze.hcl"), DB).unwrap();
    let why = take(&cfg, &all, Asked::Start).unwrap_err();
    assert!(why.contains("is not as it was"), "{why}");
    assert!(
        held(&cfg, &names, Asked::Start).is_empty(),
        "nobody may let go of it"
    );
    std::fs::remove_file(folder.join("doze.hcl")).unwrap();
    take(&cfg, &all, Asked::Start).unwrap();
    assert!(held(&cfg, &names, Asked::Reset).is_empty());
    let p = planner_in(&s.0, "second", DB);
    assert_eq!((p.taken(), p.not_to_reset()), (None, None));
    // Back on its branch, the first is the one that is refused.
    let p = planner_in(&s.0, "first", DB);
    std::fs::write(folder.join("doze.hcl"), DB).unwrap();
    assert!(p.not_to_reset().unwrap().contains("second"));
}

/// Both started it before there were notes: a start goes on, and only a reset asks.
#[test]
fn what_may_be_the_others_is_asked_about_for_a_reset_alone() {
    let s = Scratch::new("letgoboth");
    let cfg = scene(&s);
    let key = StackKey::for_config(&s.0.join("home"), &s.0.join("second/doze.hcl"));
    std::fs::create_dir_all(key.dir().join("clusters/db")).unwrap();
    let names = ["db".to_owned()];
    assert!(held(&cfg, &names, Asked::Start).is_empty());
    let all = held(&cfg, &names, Asked::Reset);
    assert_eq!(all.len(), 1);
    take(&cfg, &all, Asked::Reset).unwrap();
    assert_eq!(planner_in(&s.0, "second", DB).not_to_reset(), None);
}
