//! The second table of `crate::reset_note`: what happens to a project with a reset of it half done. Only what was agreed to
//! is deleted, by the project that asked or the one that has its place, and nothing starts on what is left.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::ContainerPlanner;
use super::reset_tests::*;
use crate::reset_note::Place;
use crate::{Daemon, StackInfo, admin, resets_owed as owed, unary};
use doze_containers_client::fake::FakeEngine;
use doze_engine::stack::Planner as _;
use doze_engine::tasks::TaskSpec;
use doze_engine::{Cause, Engine, ProcessSpec, Service};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a daemon says as it starts, with what it finished.
async fn started(e: &Engine, p: Option<&Arc<ContainerPlanner>>) -> Vec<String> {
    let all: Vec<_> = p.into_iter().cloned().collect();
    let mut said = Vec::new();
    let left = owed::finish(e, &all, owed::START, &mut |l| said.push(l)).await;
    assert!(left.is_empty());
    said
}

fn stale(e: &Engine) -> String {
    e.task_record("migrate").unwrap().stale
}

/// An engine with db's container and its volume, that does what it is asked: one look, for what is finished.
fn whole(dir: &Path) -> FakeEngine {
    start(
        dir,
        &[
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            on("volume.list", &volumes(&[data(&[OURS])])),
            always("volume.list", &volumes(&[])),
            always("container.stop", &done()),
            always("container.remove", &done()),
            always("volume.remove", &done()),
        ],
    )
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for f in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let to = to.join(f.file_name());
        if f.file_type().unwrap().is_dir() {
            copy(&f.path(), &to);
        } else {
            std::fs::copy(f.path(), to).unwrap();
        }
    }
}

/// A project whose reset was cut short as soon as it was written down, its tasks not told: the worst moment.
fn cut(s: &Scratch) -> Engine {
    let (_d, e, _p) = daemon(&s.0, DB);
    ran(&e, "migrate");
    std::fs::create_dir_all(e.stack().cluster_dir("db").join("base")).unwrap();
    half_done(&e, &owes(&e));
    e
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_that_was_moved_finishes_its_reset() {
    let s = Scratch::new("travelmoved");
    let before = cut(&s).stack().cluster_dir("db");
    std::fs::rename(s.0.join("shop"), s.0.join("moved")).unwrap();
    let (_d, e, p) = daemon_in(&s.0, "moved", DB);
    assert_ne!(e.stack().cluster_dir("db"), before);
    let fake = whole(&s.0);
    let said = started(&e, Some(&p)).await;
    assert!(said[1].starts_with("finished"), "{said:?}");
    assert_eq!(removed(&fake), ["shop-db-data"]);
    assert!(before.join("base").exists(), "no container wrote it");
    assert!(still_owed(&e).is_none());
    assert_eq!(stale(&e), "db's data is new");
}

/// Two copies of a project that is gone start at once, and both are its successor. The one that comes second, once the
/// first has finished and started db anew, deletes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_another_daemon_has_finished_meanwhile_deletes_nothing() {
    let s = Scratch::new("traveltwo");
    let (_d, e, p) = daemon(&s.0, DB);
    let base = e.stack().cluster_dir("db").join("base");
    std::fs::create_dir_all(&base).unwrap();
    let fake = whole(&s.0);
    let place = Place::of(&e.stack());
    let first = place.alone("shop-db").unwrap();
    let agreed = owes(&e).agreed();
    let second = std::thread::spawn(move || {
        let wipe = crate::wipe::Wipe {
            engine: &e,
            name: "db",
            container: Some(&p),
            agreed: &agreed,
            asked_now: false,
        };
        wipe.run()
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!second.is_finished(), "it did not wait for the first");
    drop(first);
    assert_eq!(second.join().unwrap(), Ok(None));
    assert!(fake.ops().is_empty() && base.exists());
}

/// The copy has the same container, so it cannot start on it, and it is not the one that was asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_that_starts_first_deletes_nothing_and_waits() {
    let s = Scratch::new("travelcopy");
    let first = cut(&s);
    copy(&s.0.join("shop"), &s.0.join("copy"));
    let (d, e, p) = daemon_in(&s.0, "copy", DB);
    let fake = whole(&s.0);
    let said = started(&e, Some(&p)).await;
    let there = s.0.join("shop");
    assert!(
        said.len() == 1 && said[0].contains(&*there.to_string_lossy()),
        "{said:?}"
    );
    assert!(fake.ops().is_empty(), "{:?}", fake.ops());
    assert_eq!(stale(&e), "db's data is new", "its own record, copied");
    let why = p.prepare().unwrap_err();
    assert!(why.contains("start doze there"), "{why}");
    assert!(e.wake("db", Cause::Connection).await.is_err());
    assert!(unary::off(&d, "db", false).await.is_err());
    // The one that asked finishes it, and nothing has to be done about the copy.
    let (_d, first, its) = (first.clone(), first, planner(&s.0, DB));
    assert!(started(&first, Some(&its)).await[1].starts_with("finished"));
    assert_eq!(removed(&fake), ["shop-db-data"]);
    assert_eq!(p.blocked(), None);
    assert!(!e.get("db").unwrap().off);
}

/// What the refusal says of a project that has another stack name by now: that one never finishes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_finishes_the_reset_of_a_project_that_was_renamed_when_a_person_asks() {
    let s = Scratch::new("travelrenamed");
    let its = cut(&s).stack().cluster_dir("db");
    copy(&s.0.join("shop"), &s.0.join("copy"));
    let ran_as = |name: &str| {
        let hcl = s.0.join("shop/doze.hcl");
        std::fs::write(&hcl, DB.replace("\"shop\"", &format!("\"{name}\""))).unwrap();
        doze_projects::update(&s.0.join("home/projects/shop"), |r| {
            r.config = hcl.to_string_lossy().into_owned();
            r.name = name.into();
        })
        .unwrap();
    };
    let (d, _e, p) = daemon_in(&s.0, "copy", DB);
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    ran_as("shop");
    let r = admin::reset(&d, "db", listed()).await;
    assert!(!r.ok && p.blocked().is_some(), "{}", r.error);
    ran_as("other");
    // What the other project's folder holds is not the container's: it is said to be left.
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok && its.join("base").exists(), "{}", r.error);
    let leaves = r.reset.unwrap().leaves;
    assert!(
        leaves.iter().any(|l| l.name == its.to_string_lossy()),
        "{leaves:?}"
    );
    assert_eq!(p.blocked(), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_that_starts_after_the_reset_was_finished_deletes_nothing() {
    let s = Scratch::new("travelsecond");
    let first = cut(&s);
    first.data_is_new("db").unwrap();
    copy(&s.0.join("shop"), &s.0.join("copy"));
    let fake = whole(&s.0);
    started(&first, Some(&planner(&s.0, DB))).await;
    drop(fake);
    let (_d, e, p) = daemon_in(&s.0, "copy", DB);
    let fake = whole(&s.0);
    assert!(started(&e, Some(&p)).await.is_empty());
    assert!(fake.ops().is_empty() && p.blocked().is_none());
    assert_eq!(stale(&e), "db's data is new");
}

/// `.doze` as it was before the reset, put back: while the reset is owed it is finished, and the tasks are told again;
/// once it is done, nothing is deleted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_backup_of_the_project_brings_no_reset_back() {
    let s = Scratch::new("travelbackup");
    let e = cut(&s);
    let (dot, kept) = (s.0.join("shop/.doze"), s.0.join("kept"));
    copy(&dot, &kept);
    e.data_is_new("db").unwrap();
    copy(&kept, &dot);
    assert_eq!(stale(&e), "");
    let p = planner(&s.0, DB);
    let fake = whole(&s.0);
    assert!(started(&e, Some(&p)).await[1].starts_with("finished"));
    assert_eq!(removed(&fake), ["shop-db-data"]);
    assert_eq!(stale(&e), "db's data is new");
    drop(fake);
    copy(&kept, &dot);
    let base = e.stack().cluster_dir("db").join("base");
    std::fs::create_dir_all(&base).unwrap();
    let fake = whole(&s.0);
    assert!(started(&e, Some(&p)).await.is_empty());
    assert!(fake.ops().is_empty() && base.exists());
}

/// All that is in the project's folder, on a machine with a home and an engine of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clone_on_another_machine_deletes_nothing() {
    let (s, there) = (Scratch::new("travelclone"), Scratch::new("travelthere"));
    let e = cut(&s);
    assert!(!note(&e).starts_with(s.0.join("shop")));
    copy(&s.0.join("shop"), &there.0.join("shop"));
    let (_d, e, p) = daemon(&there.0, DB);
    let fake = whole(&there.0);
    assert!(started(&e, Some(&p)).await.is_empty());
    assert!(fake.ops().is_empty() && p.blocked().is_none());
}

/// A reset that fails puts nothing in the project's folder that git would commit.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_of_a_reset_is_there_to_commit() {
    let s = Scratch::new("travelgit");
    let (d, e, _p) = daemon(&s.0, DB);
    ran(&e, "migrate");
    let _fake = start(
        &s.0,
        &[
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            always("volume.list", &volumes(&[data(&[OURS])])),
            always("container.stop", &fault("internal", "gone")),
        ],
    );
    assert!(!admin::reset(&d, "db", listed()).await.ok);
    assert!(note(&e).is_file());
    let git = |args: &[&str]| {
        let mut git = std::process::Command::new("git");
        let out = git.args(args).current_dir(s.0.join("shop")).output();
        String::from_utf8_lossy(&out.unwrap().stdout).into_owned()
    };
    git(&["init", "-q"]);
    assert_eq!(git(&["status", "--porcelain", "-uall"]), "");
}

/// On a branch whose doze.hcl has no db nothing is asked and nothing is lost; back on the first, the rest goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_block_that_is_away_for_a_while_is_finished_when_it_is_back() {
    let s = Scratch::new("travelbranch");
    let e = cut(&s);
    let lint = || Service::task("lint", TaskSpec::new(["/usr/bin/true"], "."));
    let away = Engine::builder("shop", &e.stack().data_dir)
        .home(s.0.join("home"))
        .state_file(&e.stack().state_file)
        .service(lint())
        .build()
        .unwrap();
    assert!(started(&away, None).await.is_empty());
    assert_eq!(still_owed(&e), Some(owes(&e)));
    let p = planner(&s.0, DB);
    assert!(p.blocked().unwrap().contains("is not finished"));
    let fake = whole(&s.0);
    assert!(started(&e, Some(&p)).await[1].starts_with("finished"));
    assert_eq!(removed(&fake), ["shop-db-data"]);
}

/// The project on another branch, whose doze.hcl gives the stack the name `next`.
fn on_next(s: &Scratch) -> (Daemon, Engine, Arc<ContainerPlanner>) {
    daemon(&s.0, &DB.replace("\"shop\"", "\"next\""))
}

/// An engine that has db under both stack names, with rows in both volumes, for so many looks; `after`: what is left of the volumes.
fn both_names(s: &Scratch, looks: usize, after: &[&str]) -> FakeEngine {
    let its = |stack: &str| serde_json::json!({"dev.doze.stack": stack, "dev.doze.block": "db"});
    let had = |stack: &str, id: &str| volume(&format!("{stack}-db-data"), its(stack), &[id]);
    let named = |stack: &str, id: &str| {
        let name = format!("{stack}-db");
        serde_json::json!({"on": "container.inspect", "repeat": true, "when": {"container": name},
            "frames": [made(id, &name, &its(stack))]})
        .to_string()
    };
    let all = [("shop", OURS), ("next", OTHER)];
    let left: Vec<_> = all.iter().filter(|(s, _)| after.contains(s)).collect();
    let left: Vec<_> = left.iter().map(|(s, id)| had(s, id)).collect();
    let mut lines = vec![named("shop", OURS), named("next", OTHER)];
    let look = on("volume.list", &volumes(&all.map(|(s, id)| had(s, id))));
    lines.extend(std::iter::repeat_n(look, looks));
    lines.extend([
        always("volume.list", &volumes(&left)),
        always("container.stop", &done()),
        always("container.remove", &done()),
        always("volume.remove", &done()),
    ]);
    start(&s.0, &lines)
}

/// A reset cut short on one branch, and the other has db under its own stack name, with rows: what the reset names goes,
/// and nothing else; db starts on what it has.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_branch_keeps_its_own_data_and_finishes_the_reset_of_the_first() {
    let s = Scratch::new("travelnext");
    let first = cut(&s);
    let folder = first.stack().cluster_dir("db");
    let noted = folder.join(super::first_start::FILE);
    std::fs::write(&noted, "{}").unwrap();
    let (d, e, p) = on_next(&s);
    assert_eq!(p.want.container, "next-db");
    assert_eq!(p.blocked(), None, "its own data is whole");
    let fake = both_names(&s, 1, &["next"]);
    let said = started(&e, Some(&p)).await;
    assert!(
        said.len() == 2 && said[1].contains("deleted container shop-db"),
        "{said:?}"
    );
    assert!(said[1].contains("what it has as next stays"), "{said:?}");
    assert_eq!(removed(&fake), ["shop-db-data"]);
    let gone = asked(&fake, "container.remove");
    assert!(gone.len() == 1 && gone[0]["container"] == OURS, "{gone:?}");
    assert!(!note(&first).exists() && !e.get("db").unwrap().off);
    assert!(
        folder.join("base").exists(),
        "the container did not write it"
    );
    assert!(noted.exists(), "it speaks of next's volume too");
    // Back on the first branch db is new, so its tasks run again.
    assert_eq!(stale(&e), "db's data is new");
    drop(fake);
    let _fake = both_names(&s, 1, &["next"]);
    let plan = crate::reset_plan::answer(&d, "db").await.reset.unwrap();
    let names: Vec<_> = plan.deletes.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["next-db", "next-db-data"]);
}

/// The same, and it cannot be finished: db starts all the same, a reset of it deletes its own alone, and what is owed stays
/// written down. Its tasks are told once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_first_branch_owes_is_never_in_the_way_of_another() {
    let s = Scratch::new("travelnextfails");
    let first = cut(&s);
    let (d, e, p) = on_next(&s);
    for again in [false, true] {
        let said = started(&e, Some(&p)).await;
        assert!(said[1].contains("could not be finished"), "{said:?}");
        assert!(said[1].contains("tries again"), "{said:?}");
        assert!(!said[1].contains("doze reset"), "{said:?}");
        assert_eq!(stale(&e), if again { "" } else { "db's data is new" });
        ran(&e, "migrate");
        assert!(p.blocked().is_none() && !e.get("db").unwrap().off);
    }
    let fake = both_names(&s, 2, &["shop"]);
    let r = admin::reset(&d, "db", agreed(&["next-db", "next-db-data"])).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(removed(&fake), ["next-db-data"]);
    let left = still_owed(&first).unwrap();
    assert_eq!(left.volumes, ["shop-db-data"]);
    assert!(left.folders.is_empty(), "it is another branch's too");
    assert!(planner(&s.0, DB).blocked().is_some(), "on the first branch");
}

/// The engine says nothing: the stack starts after the bound, and db with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_reset_of_the_first_branch_does_not_hold_db_on_another() {
    let s = Scratch::new("travelnextslow");
    let _first = cut(&s);
    let (d, e, p) = on_next(&s);
    std::fs::create_dir_all(s.0.join("run")).unwrap();
    let silent = std::os::unix::net::UnixListener::bind(s.0.join("run/engine.sock")).unwrap();
    let mut said = Vec::new();
    let all = std::slice::from_ref(&p);
    let left = owed::finish(&e, all, QUICK, &mut |l| said.push(l)).await;
    assert_eq!(left.len(), 1);
    owed::hold(&d, left);
    assert!(
        said.last().unwrap().contains("db starts meanwhile"),
        "{said:?}"
    );
    assert!(!e.get("db").unwrap().off && d.claim("db", "reset").is_ok());
    drop(silent);
}

/// A project was moved, and another one lies where it was. The words say what to do, and it works: that one is started,
/// which gives it a stack name of its own here, and the moved one can be reset.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moved_project_gets_past_a_stranger_in_its_old_place() {
    let s = Scratch::new("travelstranger");
    let first = cut(&s);
    let had = first.stack().cluster_dir("db");
    let shop = s.0.join("shop");
    let started_as = |name: &str| {
        doze_projects::update(&s.0.join("home/projects/shop"), |r| {
            r.config = shop.join("doze.hcl").to_string_lossy().into_owned();
            r.name = name.into();
        })
        .unwrap();
    };
    started_as("shop");
    std::fs::rename(&shop, s.0.join("moved")).unwrap();
    std::fs::create_dir_all(&shop).unwrap();
    std::fs::write(shop.join("doze.hcl"), "stack = \"stranger\"\n").unwrap();
    let (d, _e, p) = daemon_in(&s.0, "moved", DB);
    let why = p.blocked().unwrap();
    assert!(
        why.contains(&format!("in {} asked", shop.display())),
        "{why}"
    );
    assert!(why.contains("start doze there (`doze up`)"), "{why}");
    assert!(why.contains("`doze reset db` here finishes it"), "{why}");
    started_as("stranger");
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let mut all = listed().unwrap();
    all.push(had.to_string_lossy().into_owned());
    let r = admin::reset(&d, "db", Some(all)).await;
    assert!(r.ok && p.blocked().is_none(), "{}", r.error);
}

/// The project's own reset failed, then a copy of it was started: the same words finish it, the copy or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_started_since_is_not_in_the_way_of_the_projects_own_reset() {
    let s = Scratch::new("travelcircle");
    let (d, e, p) = daemon(&s.0, DB);
    std::fs::write(s.0.join("shop/doze.hcl"), DB).unwrap();
    let failing = start(
        &s.0,
        &[
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            always("volume.list", &volumes(&[data(&[OURS])])),
            always("container.stop", &fault("internal", "gone")),
        ],
    );
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.error.contains("run `doze reset db` again"), "{}", r.error);
    drop(failing);
    copy(&s.0.join("shop"), &s.0.join("copy"));
    doze_projects::update(&s.0.join("home/projects/copy"), |r| {
        r.config = s.0.join("copy/doze.hcl").to_string_lossy().into_owned();
        r.name = "shop".into();
    })
    .unwrap();
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    assert!(p.blocked().is_none() && !note(&e).exists());
    assert!(!e.get("db").unwrap().off);
}

/// db was a module, whose data its folder still has: a reset of the container removes what doze noted there and leaves the
/// rest, which the plan, the question and the answer say.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_module_left_in_the_blocks_folder_stays() {
    let s = Scratch::new("travelmodule");
    let (d, e, p) = daemon(&s.0, DB);
    let folder = e.stack().cluster_dir("db");
    std::fs::create_dir_all(folder.join("base")).unwrap();
    std::fs::write(folder.join("base/1"), "a row").unwrap();
    std::fs::write(folder.join(".doze-converged"), "x").unwrap();
    std::fs::write(folder.with_file_name("db.migrating"), "").unwrap();
    let note_of_volume = folder.join(super::first_start::FILE);
    std::fs::write(&note_of_volume, "{}").unwrap();
    // The folder is named by the stack for the daemon and by doze.hcl for the plan: in a test those are two.
    let planned = p.place().data("db");
    std::fs::create_dir_all(planned.join("base")).unwrap();
    let fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let plan = crate::reset_plan::answer(&d, "db").await.reset.unwrap();
    assert!(plan.deletes.iter().all(|i| i.what != "folder"), "{plan:?}");
    let left = plan.leaves.iter().find(|i| i.what == "folder").unwrap();
    assert_eq!(left.name, planned.to_string_lossy());
    drop(fake);
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    let did = r.reset.unwrap();
    assert!(did.deletes.iter().all(|i| i.what != "folder"), "{did:?}");
    let left = did.leaves.iter().find(|i| i.what == "folder").unwrap();
    assert_eq!(left.name, folder.to_string_lossy());
    assert!(did.empty && !left.why.is_empty(), "{did:?}");
    assert_eq!(
        std::fs::read_to_string(folder.join("base/1")).unwrap(),
        "a row"
    );
    assert!(folder.join(".doze-converged").exists(), "the module's");
    assert!(
        folder.with_file_name("db.migrating").exists(),
        "the module's"
    );
    assert!(!note_of_volume.exists() && !note(&e).exists());
    assert!(p.blocked().is_none());
}

/// What doze noted of the volume as it was first filled goes with it, and is on no list: it is no one's data.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_note_of_a_volumes_first_start_goes_with_the_volume() {
    let s = Scratch::new("travelfilled");
    let (d, e, _p) = daemon(&s.0, DB);
    let folder = e.stack().cluster_dir("db");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(super::first_start::FILE), "{}").unwrap();
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok && !folder.exists(), "{}", r.error);
    let did = r.reset.unwrap().deletes;
    assert!(did.iter().all(|i| i.what != "folder"), "{did:?}");
}

/// A folder where the record would be: nothing can be written down, so nothing goes, and the words are the way out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_in_the_place_of_the_record_is_said_with_the_way_out() {
    let s = Scratch::new("travelfolder");
    let (d, e, p) = daemon(&s.0, DB);
    std::fs::create_dir_all(note(&e)).unwrap();
    let fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let why = p.blocked().unwrap();
    let plan = crate::reset_plan::answer(&d, "db").await.reset.unwrap();
    let r = admin::reset(&d, "db", listed()).await;
    for said in [&why, &plan.refused, &r.error] {
        assert!(
            said.contains("is a folder") && said.contains("move it away"),
            "{said}"
        );
    }
    assert!(!r.ok && !fake.ops().iter().any(|o| o.ends_with("remove")));
    std::fs::rename(note(&e), s.0.join("away")).unwrap();
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok && !e.get("db").unwrap().off, "{}", r.error);
}

/// A reset asked for again that fails before it deletes anything is still half done, by the one before it: db stays off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_half_done_reset_stays_that_when_the_next_one_cannot_begin() {
    let s = Scratch::new("travelstill");
    let (d, e, _p) = daemon(&s.0, DB);
    half_done(&e, &owes(&e));
    let _fake = start(
        &s.0,
        &[
            // The look before db is stopped, and no other.
            on("container.inspect", &made(OURS, "shop-db", &ours())),
            always("container.inspect", &fault("internal", "no more")),
            always("volume.list", &volumes(&[data(&[OURS])])),
        ],
    );
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.error.contains("no more"), "{}", r.error);
    assert!(r.error.contains("stays turned off"), "{}", r.error);
    assert!(
        e.get("db").unwrap().off,
        "it is back in the run, half deleted"
    );
}

/// What was agreed to is not known, so a person is asked: the plan lists what is there, and the reset clears it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_that_does_not_read_deletes_nothing_until_a_person_is_asked() {
    for text in ["", "{", r#"{"volumes":["shop-db-data"]}"#] {
        let s = Scratch::new("travelbroken");
        let (d, e, p) = daemon(&s.0, DB);
        ran(&e, "migrate");
        half_done(&e, &owes(&e));
        std::fs::write(note(&e), text).unwrap();
        let fake = whole(&s.0);
        let said = started(&e, Some(&p)).await;
        assert!(
            said.len() == 1 && said[0].contains("does not read"),
            "{said:?}"
        );
        assert!(fake.ops().is_empty() && p.prepare().is_err());
        drop(fake);
        let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
        let r = admin::reset(&d, "db", listed()).await;
        assert!(r.ok, "{}", r.error);
        assert!(!note(&e).exists() && !e.get("db").unwrap().off);
        assert_eq!(stale(&e), "db's data is new");
    }
}

/// doze's home is in the project's folder (`home` in doze.hcl), so the record may have come with a copy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_in_the_projects_own_folder_asks_a_person() {
    let s = Scratch::new("travelinside");
    let path = s.0.join("doze.hcl").to_string_lossy().into_owned();
    let env = [(
        "DOZE_HOME".to_owned(),
        s.0.join("home").to_string_lossy().into_owned(),
    )];
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env.into(), |o| {
        doze_config::parse(DB, &path, o, false)
    })
    .unwrap();
    let block = cfg.instance("db").unwrap();
    let p = Arc::new(ContainerPlanner {
        socket: s.0.join("run/engine.sock"),
        ..ContainerPlanner::new(&cfg, block, "doze".into()).unwrap()
    });
    let e = Engine::builder("shop", &cfg.data_dir)
        .home(&cfg.home)
        .state_file(cfg.state_file())
        .service(Service::planned("db", p.clone()))
        .build()
        .unwrap();
    let sock = s.0.join("a.sock");
    let d = Daemon::at(e.clone(), Default::default(), StackInfo::default(), sock)
        .with_containers(crate::container::Containers::new(vec![p.clone()]));
    half_done(&e, &owes(&e));
    let fake = whole(&s.0);
    let said = started(&e, Some(&p)).await;
    assert!(said[0].contains("may have come with a copy"), "{said:?}");
    assert!(fake.ops().is_empty());
    drop(fake);
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok && !note(&e).exists(), "{}", r.error);
}

fn sh(line: &str) -> [String; 3] {
    ["/bin/sh".into(), "-c".into(), line.into()]
}

/// The project `dir/name` whose db is no container: its data is its folder.
fn plain(dir: &Path, name: &str) -> (Daemon, Engine, PathBuf) {
    let project = dir.join(name);
    std::fs::create_dir_all(&project).unwrap();
    let e = Engine::builder("shop", dir.join("home/projects").join(name))
        .home(dir.join("home"))
        .state_file(project.join(".doze/state.json"))
        .service(Service::process(
            "db",
            ProcessSpec::new(sh("exec sleep 600"), &project),
        ))
        .build()
        .unwrap();
    let sock = project.join("a.sock");
    let d = Daemon::at(e.clone(), Default::default(), StackInfo::default(), sock);
    let base = e.stack().cluster_dir("db").join("base");
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("row"), "data").unwrap();
    (d, e, base)
}

/// The mark is beside the data, not in the project: one project copied over another takes no data from it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_module_project_copied_over_another_deletes_nothing_of_it() {
    let s = Scratch::new("travelover");
    let ((_a, a, _), (_b, b, base)) = (plain(&s.0, "a"), plain(&s.0, "b"));
    Place::of(&a.stack()).write_mark("db").unwrap();
    // One such as an earlier build of doze kept in the project.
    std::fs::create_dir_all(s.0.join("a/.doze")).unwrap();
    std::fs::write(s.0.join("a/.doze/db.resetting"), r#"{"folder":true}"#).unwrap();
    copy(&s.0.join("a"), &s.0.join("b"));
    assert!(started(&b, None).await.is_empty());
    assert!(base.join("row").exists());
}

/// The empty mark an older doze left beside the data, before an upgrade: that doze would have deleted the folder, and so
/// does this one. Of a container too, whose volumes it said nothing of.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_an_older_doze_was_stopped_in_is_finished() {
    let s = Scratch::new("travelold");
    let (_d, e, base) = plain(&s.0, "a");
    let mark = e.stack().data_dir.join("clusters/db.resetting");
    std::fs::write(&mark, "").unwrap();
    assert!(e.wake("db", Cause::Connection).await.is_err());
    let said = started(&e, None).await;
    assert!(said[1].starts_with("finished"), "{said:?}");
    assert!(!base.exists() && !mark.exists());

    let (d, e, p) = daemon(&s.0, DB);
    let base = e.stack().cluster_dir("db").join("base");
    std::fs::create_dir_all(&base).unwrap();
    let mark = e.stack().data_dir.join("clusters/db.resetting");
    std::fs::write(&mark, "").unwrap();
    let fake = whole(&s.0);
    let said = started(&e, Some(&p)).await;
    assert!(said[1].ends_with("its data folder is removed"), "{said:?}");
    assert!(!base.exists() && fake.ops().is_empty() && p.blocked().is_none());
    drop(fake);
    // Or by the reset a person asks for.
    std::fs::write(&mark, "").unwrap();
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok && !mark.exists(), "{}", r.error);
}

/// A module's or an app's folder that did not go whole: `doze on` and a wake are refused, and a task's run is, until the
/// reset is asked for again; what the person said of it meanwhile holds after.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_starts_on_a_half_deleted_folder_whatever_it_is() {
    use std::os::unix::fs::PermissionsExt as _;
    for last in ["on", "off"] {
        let s = Scratch::new("travelhalf");
        let (d, e, base) = plain(&s.0, "a");
        e.set_off("db", last == "on").await.unwrap();
        let mode = |m| std::fs::set_permissions(&base, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o500);
        let r = admin::reset(&d, "db", None).await;
        mode(0o700);
        assert!(!r.ok && e.get("db").unwrap().off, "{}", r.error);
        let on = unary::off(&d, "db", false).await.unwrap_err().to_string();
        assert!(on.contains("`doze reset db` finishes it"), "{on}");
        assert!(unary::wake(&d, "db").await.is_err());
        let moved = admin::migrate(&d, "db").await.error;
        assert!(moved.contains("not migrated: a reset of it"), "{moved}");
        if last == "off" {
            unary::off(&d, "db", true).await.unwrap();
        }
        // Turned on by anything else, it is refused all the same, and not for having failed too often.
        e.set_off("db", false).await.unwrap();
        for _ in 0..8 {
            let why = e.wake("db", Cause::Connection).await.unwrap_err();
            assert!(why.to_string().contains("finishes it"), "{why}");
        }
        e.set_off("db", true).await.unwrap();
        assert!(base.exists());
        let r = admin::reset(&d, "db", None).await;
        assert!(r.ok && !base.exists(), "{}", r.error);
        assert_eq!(e.get("db").unwrap().off, last == "off");
        if last == "on" {
            unary::wake(&d, "db").await.unwrap();
        }
        e.shutdown().await;
    }

    let s = Scratch::new("travelhalftask");
    let (_d, e, _p) = daemon(&s.0, DB);
    Place::of(&e.stack()).write_mark("lint").unwrap();
    let why = e.run_task("lint").await.unwrap_err().to_string();
    assert!(why.contains("finishes it"), "{why}");
}

/// The tasks cannot be told that db's data is new, so nothing of it goes: of a reset just asked for nothing is left behind,
/// and one that an earlier daemon began stays written down.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_goes_before_the_tasks_are_told() {
    use std::os::unix::fs::PermissionsExt as _;
    let s = Scratch::new("traveltold");
    let (d, e, p) = daemon(&s.0, DB);
    ran(&e, "migrate");
    let dot = s.0.join("shop/.doze");
    let mode = |m| std::fs::set_permissions(&dot, std::fs::Permissions::from_mode(m)).unwrap();
    let base = e.stack().cluster_dir("db").join("base");
    std::fs::create_dir_all(&base).unwrap();
    let all = [
        "shop-db".to_owned(),
        "shop-db-data".into(),
        e.stack().cluster_dir("db").to_string_lossy().into_owned(),
    ];
    let had = data(&[OURS]);
    let fake = willing(
        &s.0,
        true,
        std::slice::from_ref(&had),
        std::slice::from_ref(&had),
    );
    mode(0o500);
    let r = admin::reset(&d, "db", Some(all.to_vec())).await;
    assert!(r.error.contains("nothing of db was removed"), "{}", r.error);
    assert!(r.error.contains("could not be told"), "{}", r.error);
    assert!(!note(&e).exists() && !e.get("db").unwrap().off);
    half_done(&e, &owes(&e));
    let said = started(&e, Some(&p)).await;
    assert!(said[1].contains("could not be told"), "{said:?}");
    assert_eq!(still_owed(&e), Some(owes(&e)));
    let ops = fake.ops();
    assert!(!ops.iter().any(|o| o.ends_with("remove")), "{ops:?}");
    assert!(base.exists());
    drop(fake);
    mode(0o700);
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", Some(all.to_vec())).await;
    assert!(r.ok && !note(&e).exists(), "{}", r.error);
    assert_eq!(stale(&e), "db's data is new");
}

/// Three resets that wait for an engine that says nothing leave the daemon a thread to work with, though it has two.
#[test]
fn many_unfinished_resets_take_one_thread() {
    let s = Scratch::new("travelthreads");
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let blocks = ["a", "b", "c"];
    let src = blocks.map(|b| format!("container \"{b}\" {{\n  image = \"postgres:17\"\n}}\n"));
    let src = format!("stack = \"shop\"\n{}", src.concat());
    let path = s.0.join("shop/doze.hcl").to_string_lossy().into_owned();
    let env = [(
        "DOZE_HOME".to_owned(),
        s.0.join("home").to_string_lossy().into_owned(),
    )];
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env.into(), |o| {
        doze_config::parse(&src, &path, o, false)
    })
    .unwrap();
    let all = blocks.map(|b| {
        let p = ContainerPlanner::new(&cfg, cfg.instance(b).unwrap(), "doze".into()).unwrap();
        Arc::new(ContainerPlanner {
            socket: s.0.join("run/engine.sock"),
            says_within: std::time::Duration::from_secs(3),
            ..p
        })
    });
    std::fs::create_dir_all(s.0.join("run")).unwrap();
    let silent = std::os::unix::net::UnixListener::bind(s.0.join("run/engine.sock")).unwrap();
    rt.block_on(async {
        let mut b = Engine::builder("shop", &cfg.data_dir)
            .home(&cfg.home)
            .state_file(cfg.state_file());
        for p in &all {
            b = b.service(Service::planned(&p.want.block, p.clone()));
        }
        let e = b.build().unwrap();
        let place = Place::of(&e.stack());
        for p in &all {
            let owed = crate::reset_note::Owed {
                containers: vec![p.want.container.clone()],
                ..Default::default()
            };
            let path = place.record(&p.want.container);
            place.write(&path, &p.want.block, &owed).unwrap();
        }
        let left = owed::finish(&e, &all, QUICK, &mut |_| {}).await;
        assert_eq!(left.len(), 3);
        // What the daemon does next, on the thread that is left.
        super::prepare_all(&all);
        let free = tokio::task::spawn_blocking(|| ());
        let within = std::time::Duration::from_millis(1500);
        assert!(tokio::time::timeout(within, free).await.is_ok(), "stalled");
        for p in &all {
            let p = p.clone();
            let asked = tokio::task::spawn_blocking(move || p.prepare());
            let said = tokio::time::timeout(within, asked).await;
            assert!(said.expect("it waited").unwrap().is_err());
        }
    });
    // Nothing answers any more, so the work ends, and nothing of it is written once the folder is gone.
    drop(silent);
    rt.shutdown_timeout(std::time::Duration::from_secs(20));
}

/// `seed` filled db through an app: it stays done, and the plan, the question and the line after name it with its command.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_that_reached_db_through_an_app_is_named() {
    let s = Scratch::new("travelapp");
    let p = planner(&s.0, DB);
    let e = Engine::builder("shop", s.0.join("home/projects/shop"))
        .home(s.0.join("home"))
        .state_file(state_of(&p))
        .service(Service::planned("db", p.clone()))
        .service(task("migrate", "db"))
        .service(Service::process("api", ProcessSpec::new(sh("exec sleep 600"), &s.0)).needs("db"))
        .service(task("seed", "api"))
        .service(task("report", "seed"))
        .build()
        .unwrap();
    for t in ["migrate", "seed"] {
        ran(&e, t);
    }
    let sock = s.0.join("a.sock");
    let d = Daemon::at(e.clone(), Default::default(), StackInfo::default(), sock)
        .with_containers(crate::container::Containers::new(vec![p]));
    let fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let plan = crate::reset_plan::answer(&d, "db").await.reset.unwrap();
    // `report` never ran.
    assert_eq!(
        (&plan.again[..], &plan.through[..]),
        (&["migrate".to_owned()][..], &["seed".to_owned()][..])
    );
    drop(fake);
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let did = admin::reset(&d, "db", listed()).await.reset.unwrap();
    assert_eq!(did, plan);
    assert!(did.words().done(None).contains("`doze task seed` runs it"));
    assert_eq!(e.task_record("seed").unwrap().stale, "");
}
