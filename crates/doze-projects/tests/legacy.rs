//! #186: state folders an older doze named another way, adopted only when they are this project's and idle; and the
//! refusals: a parent project's own folder, a held lock, a recorded process still alive, a recorded folder that is not
//! this one; a new folder holding only `run/`; and the state table, each row run twice.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

#[path = "support/legacy.rs"]
mod support;

use doze_projects::StackKey;
use doze_projects::legacy::{self, Legacy, Why};
use support::{Machine, legacy_folder, machine, parent_slug, project};

/// (a) adopted: `-c <dir>`'s old folder, named after the parent, holds this project's record.
#[test]
fn a_parent_named_folder_of_this_project_is_adopted() {
    let m = machine();
    let dir = project(&m, "shop");
    let old = legacy_folder(&m, &parent_slug(&dir), &dir.join("doze.hcl"));
    let new = StackKey::for_config(&m.home, &dir);
    let got = legacy::adopt(&m.home, &dir).unwrap();
    assert_eq!(
        got,
        Legacy::Adopted {
            from: old.dir().to_path_buf(),
            to: new.dir().to_path_buf(),
            aside: None
        }
    );
    assert_eq!(
        std::fs::read_to_string(new.dir().join("data")).unwrap(),
        "kept"
    );
    assert!(!old.dir().exists());
    assert!(
        got.line().starts_with("moved this project's state from "),
        "{}",
        got.line()
    );
}

/// (b) a symlinked spelling's old folder: another folder may have been where the link is, so it is a person's to say, unless
/// the record has this folder's number.
#[test]
fn a_symlink_named_folder_is_adopted_only_with_this_folders_number() {
    let m = machine();
    let dir = project(&m, "shop");
    let link = m.code.join("link");
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    let config = link.join("doze.hcl");
    let slugs = legacy::legacy_slugs(&config);
    assert_eq!(slugs.len(), 1, "{slugs:?}");
    let old = legacy_folder(&m, &slugs[0], &config);
    std::fs::create_dir_all(old.run_dir()).unwrap();
    let daemon = std::os::unix::net::UnixListener::bind(old.socket()).unwrap();
    let other = |p: &mut doze_projects::Project| {
        doze_projects::moved::note_folder(p, &m.code.join("doze.hcl"))
    };
    for number in [false, true] {
        if number {
            doze_projects::update(old.dir(), other).unwrap();
        }
        assert_eq!(legacy::adopt(&m.home, &config), None, "{number}");
        assert_eq!(legacy::beside(&m.home, &config), None, "{number}");
        assert_eq!(legacy::running(&m.home, &config), None, "{number}");
        assert!(old.dir().join("data").exists());
    }
    doze_projects::update(old.dir(), |p| {
        doze_projects::moved::note_folder(p, &config);
    })
    .unwrap();
    assert_eq!(legacy::running(&m.home, &config), Some(old.clone()));
    drop(daemon);
    let _ = std::fs::remove_file(old.socket());
    let got = legacy::adopt(&m.home, &config).unwrap();
    assert!(matches!(got, Legacy::Adopted { .. }), "{got:?}");
    assert!(!old.dir().exists());
    assert!(
        StackKey::for_config(&m.home, &dir.join("doze.hcl"))
            .dir()
            .join("data")
            .exists()
    );
}

/// (a) refused: two sibling folders shared the old parent-named folder; its record names the other one.
#[test]
fn a_folder_whose_record_names_a_sibling_is_left() {
    let m = machine();
    let shop = project(&m, "shop");
    let blog = project(&m, "blog");
    let old = legacy_folder(&m, &parent_slug(&shop), &blog.join("doze.hcl"));
    let got = legacy::adopt(&m.home, &shop).unwrap();
    assert_eq!(
        got,
        Legacy::Left {
            key: old.clone(),
            why: Why::Other(blog.join("doze.hcl").display().to_string())
        }
    );
    assert!(old.dir().join("data").exists(), "not moved");
    assert!(!StackKey::for_config(&m.home, &shop).dir().exists());
    assert!(got.line().contains("not this project"), "{}", got.line());
    assert_eq!(legacy::running(&m.home, &shop), None);
}

/// Refused: this project's old folder with a daemon answering on its socket; commands talk to it there.
#[test]
fn a_folder_a_daemon_runs_from_is_left_and_found() {
    let m = machine();
    let dir = project(&m, "shop");
    let old = legacy_folder(&m, &parent_slug(&dir), &dir.join("doze.hcl"));
    std::fs::create_dir_all(old.run_dir()).unwrap();
    let _daemon = std::os::unix::net::UnixListener::bind(old.socket()).unwrap();
    let got = legacy::adopt(&m.home, &dir).unwrap();
    assert_eq!(
        got,
        Legacy::Left {
            key: old.clone(),
            why: Why::Live
        }
    );
    assert!(old.dir().join("data").exists(), "not moved");
    assert_eq!(legacy::running(&m.home, &dir), Some(old));
}

/// doctor's look: a folder whose record's project now slugs elsewhere is an orphan; the project's own is not.
#[test]
fn orphans_are_folders_whose_project_slugs_elsewhere() {
    let m = machine();
    let shop = project(&m, "shop");
    let blog = project(&m, "blog");
    let old = legacy_folder(&m, &parent_slug(&shop), &shop.join("doze.hcl"));
    let own = StackKey::for_config(&m.home, &blog.join("doze.hcl"));
    doze_projects::update(own.dir(), |p| {
        p.config = blog.join("doze.hcl").display().to_string()
    })
    .unwrap();
    let found = legacy::orphans(&m.home);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].dir, old.dir());
    assert_eq!(found[0].now, StackKey::for_config(&m.home, &shop).dir());
}

/// A nested project: `~/work` has a doze.hcl, and `-c ~/work/api` once shared its `work-<h>` folder (the record says
/// api, its last writer). That folder is `~/work`'s now: never moved to api, never api's daemon.
#[test]
fn a_parent_projects_folder_is_never_moved_or_redirected_to() {
    let m = machine();
    let work = project(&m, "work");
    let api = work.join("api");
    std::fs::create_dir_all(&api).unwrap();
    std::fs::write(api.join("doze.hcl"), "").unwrap();
    let shared = legacy_folder(&m, &parent_slug(&api), &api);
    assert_eq!(
        shared,
        StackKey::for_config(&m.home, &work.join("doze.hcl")),
        "work's own folder"
    );
    std::fs::create_dir_all(shared.run_dir()).unwrap();
    let daemon = std::os::unix::net::UnixListener::bind(shared.socket()).unwrap();
    assert_eq!(
        legacy::running(&m.home, &api),
        None,
        "work's daemon is not api's"
    );
    drop(daemon);
    let _ = std::fs::remove_file(shared.socket());
    let got = legacy::adopt(&m.home, &api).unwrap();
    assert_eq!(
        got,
        Legacy::Left {
            key: shared.clone(),
            why: Why::Owned(work.clone())
        }
    );
    assert!(shared.dir().join("data").exists(), "work keeps its data");
    assert!(got.line().contains("own"), "{}", got.line());
    // Refused as work's, though its record names api: doctor says so, so api's state there is not stranded silently.
    let orphans = legacy::orphans(&m.home);
    assert_eq!(orphans.len(), 1, "{orphans:?}");
    assert_eq!(orphans[0].owner.as_deref(), Some(work.as_path()));
}

/// A recorded folder must be this folder itself: one inside it (a parent match) is another project.
#[test]
fn a_recorded_folder_inside_this_one_is_another_project() {
    let m = machine();
    let shop = project(&m, "shop");
    let sub = shop.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let old = legacy_folder(&m, &parent_slug(&shop), &sub);
    let got = legacy::adopt(&m.home, &shop).unwrap();
    assert_eq!(
        got,
        Legacy::Left {
            key: old,
            why: Why::Other(sub.display().to_string())
        }
    );
}

/// What a row of the table sets up.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Setup {
    None,
    Ours,
    Sibling,
    OursLive,
    OursLocked,
    OursEngineAlive,
    OursNewHasOnlyRun,
    OursNewHasOnlyRunDaemonLocked,
    ParentOwned,
}

/// What [`legacy::adopt`] said, coarsely.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Got {
    Nothing,
    Adopted,
    Other,
    Live,
    Busy,
    Running,
    Owned,
}

fn coarse(l: &Option<Legacy>) -> Got {
    match l {
        None => Got::Nothing,
        Some(Legacy::Adopted { .. }) => Got::Adopted,
        Some(Legacy::Left { why, .. }) => match why {
            Why::Other(_) => Got::Other,
            Why::Live => Got::Live,
            Why::Busy | Why::Starting | Why::Moving => Got::Busy,
            Why::Running(_) => Got::Running,
            Why::Owned(_) => Got::Owned,
            Why::Move(e) => panic!("move failed: {e}"),
        },
    }
}

/// What a row keeps alive while it runs: a socket, a lock, a child.
struct Kept {
    _sock: Option<std::os::unix::net::UnixListener>,
    _lock: Option<std::fs::File>,
    child: Option<std::process::Child>,
}

impl Drop for Kept {
    fn drop(&mut self) {
        if let Some(c) = &mut self.child {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Builds the row; the folder `-c` names.
fn build(m: &Machine, setup: Setup) -> (std::path::PathBuf, Kept) {
    let mut kept = Kept {
        _sock: None,
        _lock: None,
        child: None,
    };
    let (parent, name) = if setup == Setup::ParentOwned {
        (project(m, "work"), "work/shop")
    } else {
        (m.code.clone(), "shop")
    };
    let _ = parent;
    let dir = project(m, name);
    let other = project(m, "blog");
    if setup == Setup::None {
        return (dir, kept);
    }
    let names = if setup == Setup::Sibling {
        &other
    } else {
        &dir
    };
    let old = legacy_folder(m, &parent_slug(&dir), &names.join("doze.hcl"));
    std::fs::create_dir_all(old.run_dir()).unwrap();
    match setup {
        Setup::OursLive => {
            kept._sock = Some(std::os::unix::net::UnixListener::bind(old.socket()).unwrap());
        }
        Setup::OursLocked => {
            let f = std::fs::File::create(old.run_dir().join("doze.ctl.lock")).unwrap();
            f.lock().unwrap();
            kept._lock = Some(f);
        }
        Setup::OursEngineAlive => {
            let child = std::process::Command::new("sleep")
                .arg("60")
                .spawn()
                .unwrap();
            std::fs::write(
                old.run_dir().join("backend-db.pid"),
                format!(
                    "{}\n1\nterm 8000\nmark {}\n",
                    child.id(),
                    doze_os::identity::mark(child.id()).unwrap()
                ),
            )
            .unwrap();
            kept.child = Some(child);
        }
        Setup::OursNewHasOnlyRun => {
            let new = StackKey::for_config(&m.home, &dir);
            std::fs::create_dir_all(new.run_dir()).unwrap();
            std::fs::write(new.run_dir().join("doze.ctl.lock"), "").unwrap();
            std::fs::write(new.run_dir().join("doze.log"), "kept too").unwrap();
        }
        Setup::OursNewHasOnlyRunDaemonLocked => {
            // A daemon starting in the new folder: it holds the daemon lock long before it writes its pid.
            let new = StackKey::for_config(&m.home, &dir);
            std::fs::create_dir_all(new.run_dir()).unwrap();
            let f = std::fs::File::create(new.run_dir().join("doze.daemon.lock")).unwrap();
            f.lock().unwrap();
            kept._lock = Some(f);
        }
        _ => {}
    }
    (dir, kept)
}

fn listing(m: &Machine) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(m.home.join("projects"))
        .map(|r| {
            r.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// The state table: each row's first run gives its outcome; the second changes nothing (an adoption is `None` the
/// second time, a refusal the same refusal) and moves no folder.
#[test]
fn adoption_by_state_and_a_second_run_is_a_no_op() {
    let table = [
        (Setup::None, Got::Nothing),
        (Setup::Ours, Got::Adopted),
        (Setup::Sibling, Got::Other),
        (Setup::OursLive, Got::Live),
        (Setup::OursLocked, Got::Busy),
        (Setup::OursEngineAlive, Got::Running),
        (Setup::OursNewHasOnlyRun, Got::Adopted),
        (Setup::OursNewHasOnlyRunDaemonLocked, Got::Busy),
        (Setup::ParentOwned, Got::Owned),
    ];
    for (setup, want) in table {
        let m = machine();
        let (dir, _kept) = build(&m, setup);
        let first = legacy::adopt(&m.home, &dir);
        assert_eq!(coarse(&first), want, "row {setup:?}: {first:?}");
        if want == Got::Adopted {
            let new = StackKey::for_config(&m.home, &dir);
            assert_eq!(
                std::fs::read_to_string(new.dir().join("data")).unwrap(),
                "kept",
                "row {setup:?}"
            );
        }
        if setup == Setup::OursNewHasOnlyRun {
            // What the new folder held was set aside, not deleted.
            let aside: Vec<String> = listing(&m)
                .into_iter()
                .filter(|n| n.contains(".replaced-"))
                .collect();
            assert_eq!(aside.len(), 1, "{aside:?}");
            let kept = m.home.join("projects").join(&aside[0]).join("run/doze.log");
            assert_eq!(std::fs::read_to_string(kept).unwrap(), "kept too");
        }
        if setup == Setup::OursNewHasOnlyRunDaemonLocked {
            let old = StackKey::new(m.home.join("projects").join(parent_slug(&dir)));
            assert!(old.dir().join("data").exists(), "nothing touched");
            let new = StackKey::for_config(&m.home, &dir);
            let mut held: Vec<String> = std::fs::read_dir(new.run_dir())
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            held.sort();
            assert_eq!(
                held,
                ["doze.daemon.lock"],
                "the starting daemon's folder is untouched"
            );
        }
        let after = listing(&m);
        let second = legacy::adopt(&m.home, &dir);
        match want {
            Got::Adopted | Got::Nothing => assert_eq!(second, None, "row {setup:?}"),
            _ => assert_eq!(second, first, "row {setup:?}"),
        }
        assert_eq!(
            listing(&m),
            after,
            "row {setup:?}: the second run moved nothing"
        );
    }
}

/// A folder adoption set aside is no project: `list`, `running` and `orphans` skip it; `set_aside` lists it, and
/// when.
#[test]
fn a_set_aside_folder_is_no_project() {
    let m = machine();
    let dir = project(&m, "shop");
    let new = StackKey::for_config(&m.home, &dir);
    let aside = m
        .home
        .join("projects")
        .join(format!("{}.replaced-20261129T141500Z", new.slug()));
    let config = dir.join("doze.hcl").display().to_string();
    doze_projects::update(&aside, |p| p.config = config).unwrap();
    std::fs::create_dir_all(aside.join("run")).unwrap();
    std::fs::write(aside.join("run/doze.admin.sock"), "").unwrap();
    assert!(doze_projects::list(&m.home).is_empty(), "not a project");
    assert!(
        doze_projects::running(&m.home).is_empty(),
        "not a running stack"
    );
    assert!(legacy::orphans(&m.home).is_empty(), "not an orphan");
    let found = legacy::set_aside(&m.home);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].dir, aside);
    assert_eq!(found[0].when, "20261129T141500Z");
}

/// The project's data is on its way from another folder: an old one is not put where that goes. Nor when what is written
/// of it does not read.
#[test]
fn nothing_is_adopted_while_the_project_s_data_is_half_way() {
    use doze_projects::half_way::{Of, Plan};
    let m = machine();
    let dir = project(&m, "shop");
    let config = dir.join("doze.hcl");
    let old = legacy_folder(&m, &parent_slug(&dir), &config);
    let new = StackKey::for_config(&m.home, &dir);
    let from = doze_projects::load(old.dir()).unwrap().unwrap();
    let here = Of {
        dir: new.dir(),
        config: &config,
        stack: "shop",
    };
    let plan = serde_json::to_vec(&Plan::take(&from, here)).unwrap();
    let file = new.dir().with_extension("moving");
    for text in [&plan[..], b"{"] {
        std::fs::write(&file, text).unwrap();
        assert_eq!(legacy::adopt(&m.home, &dir), None);
        assert!(old.dir().join("data").exists() && !new.dir().exists());
    }
    std::fs::remove_file(&file).unwrap();
    let got = legacy::adopt(&m.home, &dir);
    assert!(matches!(got, Some(Legacy::Adopted { .. })), "{got:?}");
}

/// One of another name is not this project's for what its record says today: the question is a person's ([`doze_projects::moved`]).
#[test]
fn an_old_folder_is_known_by_its_name_and_not_by_its_record_alone() {
    let m = machine();
    let dir = project(&m, "shop");
    let config = dir.join("doze.hcl");
    let old = legacy_folder(&m, &parent_slug(&dir), &config);
    let block = |key: &StackKey| {
        std::fs::create_dir_all(key.dir().join("clusters/db")).unwrap();
        std::fs::write(key.dir().join("clusters/db/file"), "x").unwrap();
    };
    assert_eq!(legacy::beside(&m.home, &dir), None, "nothing of a block");
    block(&old);
    let other = legacy_folder(&m, "elsewhere-12345678", &config);
    block(&other);
    // Opened by its file the old name is another.
    assert_eq!(legacy::beside(&m.home, &config), None);
    assert_eq!(legacy::adopt(&m.home, &config), None);
    assert_eq!(legacy::beside(&m.home, &dir), Some(old.clone()));
    let new = StackKey::for_config(&m.home, &config);
    for left in [&other, &old] {
        doze_projects::update(new.dir(), |p| {
            doze_projects::moved::note_left(p, left.dir());
        })
        .unwrap();
    }
    // A person said so, of both.
    for left in [&other, &old] {
        assert!(doze_projects::moved::left(new.dir(), left.dir()));
    }
    assert_eq!(legacy::beside(&m.home, &dir), None);
    assert_eq!(legacy::adopt(&m.home, &dir), None);
    std::fs::remove_dir_all(new.dir()).unwrap();
    let got = legacy::adopt(&m.home, &dir);
    assert!(matches!(got, Some(Legacy::Adopted { .. })), "{got:?}");
    assert!(other.dir().exists());
}
