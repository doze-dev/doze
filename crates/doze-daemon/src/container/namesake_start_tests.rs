//! A start of a block whose container another project folder has: refused before anything is asked of the engine but
//! whether there is something to take, and never for the folder that was there first.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::ContainerPlanner;
use super::reset_tests::*;
use doze_containers_client::fake::FakeEngine;
use doze_engine::Cause;
use doze_engine::stack::Planner as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The project in `dir/name`, with this doze.hcl, as `doze up` leaves it known to doze.
fn project(s: &Scratch, name: &str, src: &str, ran_as: &str) -> Arc<ContainerPlanner> {
    let p = planner_in(&s.0, name, DB);
    let hcl = s.0.join(name).join("doze.hcl");
    match src {
        "" => std::fs::write(hcl.with_file_name("README.md"), src).unwrap(),
        src => std::fs::write(&hcl, src).unwrap(),
    }
    // By the folder as spelled, so a link to a project has a record of its own here.
    doze_projects::update(&s.0.join("home/projects").join(name), |r| {
        r.config = hcl.to_string_lossy().into_owned();
        r.name = ran_as.into();
    })
    .unwrap();
    p
}

/// What a start of db in the folder `name` leaves with doze.
fn started(s: &Scratch, name: &str) {
    let dir = s.0.join("home/projects").join(name).join("clusters/db");
    std::fs::create_dir_all(dir).unwrap();
}

fn note(s: &Scratch) -> PathBuf {
    s.0.join("home/held/shop-db.json")
}

/// The folder the note names; empty: there is none.
fn noted(s: &Scratch) -> String {
    let Ok(text) = std::fs::read_to_string(note(s)) else {
        return String::new();
    };
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let folder = Path::new(v["project"].as_str().unwrap()).file_name();
    folder.unwrap().to_string_lossy().into_owned()
}

fn write_note(s: &Scratch, folder: &str) {
    std::fs::create_dir_all(note(s).parent().unwrap()).unwrap();
    let project = std::fs::canonicalize(&s.0).unwrap().join(folder);
    let text = serde_json::json!({ "project": project }).to_string();
    std::fs::write(note(s), text).unwrap();
}

/// What the engine has of shop's db.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Has {
    Container,
    Volume,
    Nothing,
}

fn engine(s: &Scratch, has: Has) -> FakeEngine {
    let inspect = match has {
        Has::Container => made(OURS, "shop-db", &ours()),
        _ => fault("not-found", "no such container: shop-db"),
    };
    let all = match has {
        Has::Nothing => volumes(&[]),
        _ => volumes(&[data(&[])]),
    };
    let lines = [
        always("container.inspect", &inspect),
        always("volume.list", &all),
    ];
    start(&s.0, &lines)
}

/// Nothing was asked of the engine but looks.
fn only_looked(fake: &FakeEngine, what: &str) {
    let ops = fake.ops();
    let look = |o: &String| o == "container.inspect" || o == "volume.list";
    assert!(ops.iter().all(look), "{what}: {ops:?}");
}

const SHOP: (&str, &str) = (DB, "shop");
/// The other's, on a branch without db, and with a new name.
const BARE: &str = "stack = \"shop\"\n";
const TWO: &str = "stack = \"shop-two\"\ncontainer \"db\" {\n  image = \"postgres:17\"\n}\n";
const SHARES: &str =
    "stack = \"shop\"\ncontainer \"db\" {\n  image = \"postgres:17\"\n  shared = true\n}\n";
/// Its folder is there with files of its own and no doze.hcl, as on another git branch.
const NO_FILE: (&str, &str) = ("", "shop");
const YES: bool = true;
const NO: bool = false;

/// What is known (the other's doze.hcl and the name it last ran as; the note; whether here and the other have started
/// db), what the engine has, and whose the container is noted to be after a start here: refused when it is the other's.
type Row = (
    &'static str,
    (&'static str, &'static str),
    &'static str,
    (bool, bool),
    Has,
    &'static str,
);

#[rustfmt::skip]
const NOTED: [Row; 11] = [
    ("the other's", SHOP, "other", (NO, YES), Has::Container, "other"),
    ("a volume alone", SHOP, "other", (NO, YES), Has::Volume, "other"),
    ("nothing there", SHOP, "other", (NO, YES), Has::Nothing, "here"),
    ("here ran too", SHOP, "other", (YES, YES), Has::Container, "other"),
    ("ours", SHOP, "here", (YES, YES), Has::Container, "here"),
    ("ours, no trace", SHOP, "here", (NO, YES), Has::Container, "here"),
    ("a branch without db", (BARE, "shop"), "other", (NO, YES), Has::Container, "other"),
    ("renamed, not run since", (TWO, "shop"), "other", (NO, YES), Has::Container, "other"),
    ("a branch without doze.hcl", NO_FILE, "other", (NO, YES), Has::Container, "other"),
    ("one it shares", (SHARES, "old"), "other", (NO, YES), Has::Container, "here"),
    ("ran under its new name", (TWO, "shop-two"), "other", (NO, YES), Has::Container, "here"),
];

#[rustfmt::skip]
const NOT_NOTED: [Row; 9] = [
    ("the other alone", SHOP, "", (NO, YES), Has::Container, "other"),
    ("here alone", SHOP, "", (YES, NO), Has::Container, "here"),
    ("both", SHOP, "", (YES, YES), Has::Container, ""),
    ("both, nothing there", SHOP, "", (YES, YES), Has::Nothing, "here"),
    ("neither", SHOP, "", (NO, NO), Has::Container, "here"),
    ("the other does not read", ("stack = ", "shop"), "", (YES, NO), Has::Container, ""),
    ("the other alone, no doze.hcl", NO_FILE, "", (NO, YES), Has::Container, "other"),
    ("here alone, the other has no doze.hcl", NO_FILE, "", (YES, NO), Has::Container, ""),
    ("the other as another stack", (DB, "old"), "", (NO, YES), Has::Container, ""),
];

fn row(tag: &str, row: Row) {
    let (what, (src, ran_as), its_note, (me, other), has, after) = row;
    let refused = after == "other";
    let s = Scratch::new(tag);
    project(&s, "other", src, ran_as);
    let p = project(&s, "here", DB, "shop");
    for name in [(other, "other"), (me, "here")] {
        if name.0 {
            started(&s, name.1);
        }
    }
    if !its_note.is_empty() {
        write_note(&s, its_note);
    }
    let fake = engine(&s, has);
    let why = p.blocked();
    assert_eq!(why.is_some(), refused, "{what}: {why:?}");
    assert_eq!(p.take().err(), why, "{what}: one rule");
    assert_eq!(noted(&s), after, "{what}");
    only_looked(&fake, what);
    let Some(why) = why else {
        return;
    };
    let there = s.0.join("other").to_string_lossy().into_owned();
    for said in [&*there, "its own `stack = \"…\"`", "empty"] {
        assert!(why.contains(said), "{what}: {why}");
    }
    // The one that has it is never in its own way.
    assert_eq!(planner_in(&s.0, "other", DB).blocked(), None, "{what}");
}

#[test]
fn a_start_takes_nothing_that_is_noted_as_another_folders() {
    NOTED.into_iter().for_each(|r| row("startnoted", r));
}

#[test]
fn a_container_from_before_notes_is_the_folders_that_started_it_alone() {
    NOT_NOTED.into_iter().for_each(|r| row("startbefore", r));
}

/// A second worktree of one project is told that it is one, and what names it.
#[test]
fn a_second_worktree_is_told_how_to_have_a_name() {
    let s = Scratch::new("startworktree");
    project(&s, "first", DB, "shop");
    started(&s, "first");
    let p = project(&s, "second", DB, "shop");
    let its = s.0.join("first/.git/worktrees/second");
    std::fs::create_dir_all(&its).unwrap();
    std::fs::write(its.join("commondir"), "../..").unwrap();
    let file = format!("gitdir: {}", its.display());
    std::fs::write(s.0.join("second/.git"), file).unwrap();
    let _fake = engine(&s, Has::Container);
    let why = p.blocked().unwrap();
    for said in [
        "git worktrees of one project",
        "`DOZE_STACK=shop-second` in ",
        "empty",
    ] {
        assert!(why.contains(said), "{why}");
    }
}

/// A whole daemon of the second folder, up and down: the first one's container is not started, stopped or put to sleep.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_second_folder_does_nothing_to_the_container_of_the_first() {
    let s = Scratch::new("startsecond");
    project(&s, "first", DB, "shop");
    started(&s, "first");
    project(&s, "second", DB, "shop");
    let fake = engine(&s, Has::Container);
    let (d, e, p) = daemon_in(&s.0, "second", DB);
    for _ in 0..4 {
        let why = e.wake("db", Cause::Connection).await.unwrap_err();
        assert!(why.to_string().contains("first"), "{why}");
    }
    let said = e.get("db").unwrap().last_error;
    assert!(said.contains("has the same stack name"), "{said}");
    assert!(!said.contains("stopped trying"), "{said}");
    let left = s.0.join("home/projects/second/clusters/db");
    assert!(!left.exists(), "a refused start looks like one that ran");
    super::truth_run::after_look(&p, super::Asked::Off, &|| true)
        .await
        .unwrap();
    let r = crate::unary::off(&d, "db", false).await;
    assert!(r.is_ok(), "{r:?}");
    e.shutdown().await;
    super::stop_all_left(std::slice::from_ref(&p)).await;
    only_looked(&fake, "up and down");
    assert_eq!(noted(&s), "first");
}

/// The first folder is moved: its next start has its container, and the note follows it.
#[test]
fn a_moved_folder_keeps_its_container() {
    let s = Scratch::new("startmoved");
    project(&s, "first", DB, "shop");
    started(&s, "first");
    write_note(&s, "first");
    let _fake = engine(&s, Has::Container);
    std::fs::rename(s.0.join("first"), s.0.join("moved")).unwrap();
    let p = project(&s, "moved", DB, "shop");
    assert_eq!(p.blocked(), None);
    p.take().unwrap();
    assert_eq!(noted(&s), "moved");
    // With a newcomer about that has never started db, too.
    std::fs::remove_dir_all(s.0.join("home/projects/moved")).unwrap();
    write_note(&s, "first");
    project(&s, "newcomer", DB, "shop");
    let p = project(&s, "moved", DB, "shop");
    p.take().unwrap();
    assert_eq!(noted(&s), "moved");
    // And from before there were notes, with another folder about that used it once.
    std::fs::remove_file(note(&s)).unwrap();
    project(&s, "worktree", DB, "shop");
    started(&s, "worktree");
    assert_eq!(p.blocked(), None);
}

/// It may be a new project that has the name by chance: its first start says whose data it goes on with, and no other does.
#[test]
fn a_first_start_on_a_gone_projects_container_is_said() {
    let s = Scratch::new("startinherits");
    project(&s, "first", DB, "shop");
    started(&s, "first");
    write_note(&s, "first");
    let fake = engine(&s, Has::Container);
    let p = project(&s, "new", DB, "shop");
    assert_eq!(p.inherits(), None, "the other is there, and has it");
    std::fs::remove_dir_all(s.0.join("first")).unwrap();
    assert_eq!(p.inherits(), Some(s.0.join("first")));
    only_looked(&fake, "it only looks");
    p.take().unwrap();
    assert_eq!(p.inherits(), None, "it is this one's now");
    // A new name finds nothing.
    let s = Scratch::new("startinheritsnot");
    project(&s, "first", DB, "shop");
    started(&s, "first");
    std::fs::remove_dir_all(s.0.join("first")).unwrap();
    let _fake = engine(&s, Has::Nothing);
    assert_eq!(project(&s, "new", DB, "shop").inherits(), None);
}

/// Whether another folder has it still, by what is on the disk where its doze.hcl was.
#[test]
fn the_disk_tells_a_moved_folder_from_a_branch_without_the_file() {
    type Leave = fn(&Path);
    let gone: Leave = |f| std::fs::remove_dir_all(f).unwrap();
    let rows: [(&str, Leave, bool); 5] = [
        ("moved or deleted", gone, false),
        (
            "what doze writes is all there is",
            |f| {
                std::fs::remove_file(f.join("doze.hcl")).unwrap();
                std::fs::create_dir_all(f.join(".doze")).unwrap();
                std::fs::write(f.join(".doze/state.json"), "{}").unwrap();
            },
            false,
        ),
        (
            "empty",
            |f| std::fs::remove_file(f.join("doze.hcl")).unwrap(),
            false,
        ),
        (
            "another branch",
            |f| {
                std::fs::rename(f.join("doze.hcl"), f.join("README.md")).unwrap();
            },
            true,
        ),
        (
            "another branch, with a folder alone",
            |f| {
                std::fs::remove_file(f.join("doze.hcl")).unwrap();
                std::fs::create_dir_all(f.join(".git")).unwrap();
            },
            true,
        ),
    ];
    for (what, leave, has) in rows {
        for known in [true, false] {
            let s = Scratch::new("startdisk");
            project(&s, "first", DB, "shop");
            started(&s, "first");
            write_note(&s, "first");
            leave(&s.0.join("first"));
            if !known {
                std::fs::remove_dir_all(s.0.join("home/projects/first")).unwrap();
            }
            let _fake = engine(&s, Has::Container);
            let p = project(&s, "here", DB, "shop");
            assert_eq!(p.blocked().is_some(), has, "{what}, known: {known}");
            assert_eq!(p.not_to_reset().is_some(), has, "{what}, known: {known}");
        }
    }
}

/// The disk it is on is not plugged in.
#[test]
fn a_folder_on_a_disk_that_is_away_has_its_container_still() {
    let disks = if cfg!(target_os = "macos") {
        "/Volumes"
    } else {
        "/mnt"
    };
    let away = Path::new(disks).join("dz-no-such-disk/first");
    let s = Scratch::new("startaway");
    doze_projects::update(&s.0.join("home/projects/first"), |r| {
        r.config = away.join("doze.hcl").to_string_lossy().into_owned();
        r.name = "shop".into();
    })
    .unwrap();
    started(&s, "first");
    let _fake = engine(&s, Has::Container);
    let p = project(&s, "here", DB, "shop");
    let why = p.blocked().unwrap();
    assert!(
        why.contains("cannot be looked at now") && !why.contains("at a terminal"),
        "{why}"
    );
    assert!(p.not_to_reset().is_some());
}

/// A link to the folder is the folder.
#[test]
fn a_link_to_the_folder_has_its_container() {
    let s = Scratch::new("startlink");
    project(&s, "first", DB, "shop");
    started(&s, "first");
    std::os::unix::fs::symlink(s.0.join("first"), s.0.join("link")).unwrap();
    let p = project(&s, "link", DB, "shop");
    let fake = engine(&s, Has::Container);
    assert_eq!(p.blocked(), None);
    write_note(&s, "first");
    assert_eq!(p.blocked(), None);
    only_looked(&fake, "through the link");
}

/// The one that has it may reset it, whoever has come since with its name; the other may not.
#[test]
fn a_reset_goes_by_the_same_rule() {
    let s = Scratch::new("startreset");
    let first = project(&s, "first", DB, "shop");
    let second = project(&s, "second", DB, "shop");
    assert!(first.not_to_reset().is_some() && second.not_to_reset().is_some());
    started(&s, "first");
    assert_eq!(first.not_to_reset(), None);
    assert!(second.not_to_reset().unwrap().contains("first"));
}

/// Names that run together: what the labels say another block made is not this one's, for a start and for a reset.
#[test]
fn what_another_block_made_is_not_taken_for_its_name() {
    use super::request::{BLOCK_LABEL, STACK_LABEL};
    let by = |stack: &str, block: &str| serde_json::json!({STACK_LABEL: stack, BLOCK_LABEL: block});
    let older = serde_json::json!({ STACK_LABEL: "shop" });
    let none = serde_json::json!({});
    // The labels, and what the words say of their maker; empty: the start goes on.
    for (labels, whose) in [
        (by("sh", "op-db"), "the block op-db of the stack sh"),
        (by("shop", "d-b"), "the block d-b of this stack"),
        (serde_json::json!({ STACK_LABEL: "sh" }), "the stack sh"),
        (by("shop", "db"), ""),
        (older, ""),
        (none.clone(), ""),
    ] {
        for what in ["container", "volume"] {
            // A person may give a volume to a block, and no container.
            let whose = match (what, labels == none) {
                ("container", true) => "doze did not make it",
                _ => whose,
            };
            let s = Scratch::new("startclash");
            let p = project(&s, "here", DB, "shop");
            let inspect = match what {
                "container" => made(OURS, "shop-db", &labels),
                _ => fault("not-found", "no such container: shop-db"),
            };
            let all = match what {
                "volume" => volumes(&[volume("shop-db-data", labels.clone(), &[])]),
                _ => volumes(&[]),
            };
            let lines = [
                always("container.inspect", &inspect),
                always("volume.list", &all),
            ];
            let fake = start(&s.0, &lines);
            let why = p.blocked();
            assert_eq!(why.is_some(), !whose.is_empty(), "{what} {labels}: {why:?}");
            assert_eq!(p.take().err(), why, "{what} {labels}: one rule");
            assert_eq!(p.is_anothers(), what == "container" && why.is_some());
            only_looked(&fake, what);
            let Some(why) = why else {
                continue;
            };
            assert!(
                why.contains(whose) && why.contains("another name in "),
                "{why}"
            );
            assert_eq!(
                why.contains("`stack = \"…\"`"),
                whose.contains("the stack"),
                "{why}"
            );
            assert_eq!(noted(&s), "", "not taken");
            let plan = p.reset_plan(&Default::default(), true);
            assert_eq!(plan.unwrap_err(), why, "a reset says the same");
        }
    }
}

/// The daemon's end leaves another block's container as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_daemons_end_does_not_stop_another_blocks_container() {
    let s = Scratch::new("startclashend");
    let labels = serde_json::json!({ super::request::STACK_LABEL: "sh" });
    let lines = [
        always("container.inspect", &made(OURS, "shop-db", &labels)),
        always("volume.list", &volumes(&[])),
    ];
    let fake = start(&s.0, &lines);
    let (_d, e, p) = daemon(&s.0, DB);
    for _ in 0..4 {
        let why = e.wake("db", Cause::Connection).await.unwrap_err();
        assert!(why.to_string().contains("the stack sh"), "{why}");
    }
    assert!(!e.get("db").unwrap().last_error.contains("stopped trying"));
    super::truth_run::after_look(&p, super::Asked::Off, &|| true)
        .await
        .unwrap();
    e.shutdown().await;
    super::stop_all_left(std::slice::from_ref(&p)).await;
    only_looked(&fake, "the end");
}

/// A shared container is meant for every folder: whatever is noted of its name, and whoever declares it.
#[test]
fn a_shared_container_is_never_another_folders() {
    let s = Scratch::new("startshared");
    project(&s, "other", DB, doze_projects::shared::NAME);
    started(&s, "other");
    write_note(&s, "other");
    let mut p = (*project(&s, "here", DB, "shop")).clone();
    assert!(matches!(p.whose(), super::namesake::Whose::Theirs(_)));
    p.want.stack = doze_projects::shared::NAME.into();
    assert_eq!(p.whose(), super::namesake::Whose::Ours);
    assert_eq!((p.is_another_folders(), p.not_to_reset()), (false, None));
}

/// Before the data of an older state folder is taken over: whose the containers are then. The other's doze.hcl and the name it
/// last ran as; the note; whether here and the other have started db; what the engine has; whether the state folder is the
/// other's own; and who is in the way, when the stack gets the name with the data and when it had it: nobody, or the other,
/// which has to run once more under a new name, or only to have one.
#[rustfmt::skip]
#[test]
fn before_data_is_taken_over_it_is_known_whose_the_name_is() {
    const RUNS: Option<bool> = Some(true);
    const SAYS: Option<bool> = Some(false);
    for (what, (src, ran_as), its_note, (me, other), has, its_own, new, had) in [
        ("the other's", SHOP, "other", (NO, YES), Has::Container, NO, RUNS, RUNS),
        ("the other's, nothing there", SHOP, "other", (NO, YES), Has::Nothing, NO, RUNS, None),
        ("the other alone started", SHOP, "", (NO, YES), Has::Container, NO, RUNS, RUNS),
        ("both", SHOP, "", (YES, YES), Has::Container, NO, RUNS, None),
        ("ours", SHOP, "here", (YES, YES), Has::Container, NO, None, None),
        ("the other never started", SHOP, "", (YES, NO), Has::Container, NO, None, None),
        ("it has another name and ran", (TWO, "shop-two"), "other", (NO, YES), Has::Container, NO, None, None),
        ("it has another name and did not", (TWO, "shop"), "other", (NO, YES), Has::Container, NO, RUNS, RUNS),
        ("its state is what is taken", SHOP, "other", (NO, YES), Has::Container, YES, SAYS, SAYS),
        ("so, and it has another name", (TWO, "shop"), "other", (NO, YES), Has::Container, YES, None, None),
    ] {
        let s = Scratch::new("takeover");
        project(&s, "other", src, ran_as);
        let p = project(&s, "here", DB, "shop");
        for name in [(other, "other"), (me, "here")].into_iter().filter(|n| n.0) {
            started(&s, name.1);
        }
        if !its_note.is_empty() {
            write_note(&s, its_note);
        }
        let fake = engine(&s, has);
        let old = s.0.join("home/projects").join(if its_own { "other" } else { "older" });
        for (new, want) in [(true, new), (false, had)] {
            let holder = p.in_the_way(&old, new);
            assert_eq!(holder.as_ref().map(|h| h.must_run), want, "{what}, new {new}: {holder:?}");
            assert!(holder.is_none_or(|h| h.folder.ends_with("other")), "{what}");
        }
        assert_eq!(noted(&s), its_note, "{what}: a look writes nothing");
        only_looked(&fake, what);
    }
}
