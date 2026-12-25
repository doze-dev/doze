//! The first table of `crate::reset_note`, row by row: each step of a reset at which the daemon can die, what is on disk and in
//! the engine then, and what the next start does. A second start finds nothing left to do.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::reset_tests::*;
use crate::reset_note::{Owed, Place};
use crate::{admin, resets_owed as owed};
use doze_containers_client::fake::FakeEngine;
use doze_engine::Engine;
use serde_json::json;
use std::path::Path;

/// What a whole reset of these tests' db owes, as the reset itself writes it.
fn whole(e: &Engine) -> Owed {
    Owed {
        volumes: BOTH.iter().map(|n| (*n).to_owned()).collect(),
        ..owes(e)
    }
}

/// Where the daemon died: what is there, and what the next start deletes.
struct Row {
    dies: &'static str,
    /// The record is there.
    written: bool,
    container: bool,
    volumes: &'static [&'static str],
    folder: bool,
    /// `migrate` was told already that db's data is new.
    told: bool,
    /// The next start: the volumes it removes, or `None` when it has no reset to finish.
    finishes: Option<&'static [&'static str]>,
}

const BOTH: &[&str] = &["shop-db-data", DRAWN];
const ONE: &[&str] = &[DRAWN];

const TABLE: [Row; 9] = [
    Row {
        told: false,
        ..row(
            "before the record is written",
            false,
            true,
            BOTH,
            true,
            None,
        )
    },
    Row {
        told: false,
        ..row(
            "after the record is written",
            true,
            true,
            BOTH,
            true,
            Some(BOTH),
        )
    },
    row(
        "after the tasks were told",
        true,
        true,
        BOTH,
        true,
        Some(BOTH),
    ),
    // Stopped or not, the engine has it.
    row(
        "after the container stopped",
        true,
        true,
        BOTH,
        true,
        Some(BOTH),
    ),
    row(
        "after the container went",
        true,
        false,
        BOTH,
        true,
        Some(BOTH),
    ),
    row("between two volumes", true, false, ONE, true, Some(ONE)),
    row("after the volumes went", true, false, &[], true, Some(&[])),
    row("after the folder went", true, false, &[], false, Some(&[])),
    row("after the record went", false, false, &[], false, None),
];

const fn row(
    dies: &'static str,
    written: bool,
    container: bool,
    volumes: &'static [&'static str],
    folder: bool,
    finishes: Option<&'static [&'static str]>,
) -> Row {
    Row {
        dies,
        written,
        container,
        volumes,
        folder,
        told: true,
        finishes,
    }
}

fn engine_of(dir: &Path, r: &Row) -> FakeEngine {
    let used: &[&str] = if r.container { &[OURS] } else { &[] };
    let there: Vec<_> = r
        .volumes
        .iter()
        .map(|n| match *n {
            DRAWN => volume(DRAWN, json!({}), used),
            _ => data(used),
        })
        .collect();
    let inspect = match r.container {
        true => made(OURS, "shop-db", &ours()),
        false => fault("not-found", "no such container: shop-db"),
    };
    start(
        dir,
        &[
            always("container.inspect", &inspect),
            on("volume.list", &volumes(&there)),
            always("volume.list", &volumes(&[])),
            always("container.stop", &fault("unchanged", "it is not running")),
            always("container.remove", &done()),
            always("volume.remove", &done()),
        ],
    )
}

fn stale(e: &Engine) -> String {
    e.task_record("migrate").unwrap().stale
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wherever_the_daemon_dies_the_next_start_finishes_the_reset() {
    for (i, r) in TABLE.iter().enumerate() {
        let (s, dies) = (Scratch::new(&format!("step{i}")), r.dies);
        let (_d, e, p) = daemon(&s.0, DB);
        let folder = e.stack().cluster_dir("db");
        if r.folder {
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(crate::container::first_start::FILE), "{}").unwrap();
        }
        ran(&e, "migrate");
        if r.written {
            half_done(&e, &whole(&e));
        }
        if r.told {
            e.data_is_new("db").unwrap();
        }
        let fake = engine_of(&s.0, r);
        let mut said = Vec::new();
        for _ in 0..2 {
            let all = std::slice::from_ref(&p);
            owed::finish(&e, all, owed::START, &mut |l| said.push(l)).await;
        }
        assert!(!note(&e).exists(), "{dies}: the record is left");
        assert!(!e.get("db").unwrap().off, "{dies}: db is off");
        let Some(volumes) = r.finishes else {
            assert!(said.is_empty() && fake.ops().is_empty(), "{dies}: {said:?}");
            assert_eq!(folder.exists(), r.folder, "{dies}");
            assert_eq!(stale(&e).is_empty(), !r.told, "{dies}");
            continue;
        };
        assert_eq!(said.len(), 2, "{dies}: {said:?}");
        assert!(said[1].starts_with("finished the reset"), "{said:?}");
        assert_eq!(removed(&fake), volumes, "{dies}");
        let containers = asked(&fake, "container.remove").len();
        assert_eq!(containers, usize::from(r.container), "{dies}");
        assert!(!folder.exists(), "{dies}: the folder is left");
        assert_eq!(stale(&e), "db's data is new", "{dies}");
    }
}

/// The table's record is the one a reset writes, before it asks the engine for anything that deletes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_record_is_whole_before_the_first_thing_goes() {
    let s = Scratch::new("stepnote");
    let (d, e, _p) = daemon(&s.0, DB);
    let had = volumes(&[data(&[OURS]), volume(DRAWN, json!({}), &[OURS])]);
    let fake = start(
        &s.0,
        &[
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            always("volume.list", &had),
            always("container.stop", &fault("internal", "the disk went away")),
        ],
    );
    let r = admin::reset(&d, "db", listed()).await;
    assert!(!r.ok);
    assert_eq!(still_owed(&e), Some(whole(&e)));
    assert!(asked(&fake, "container.remove").is_empty());
}

/// db is no container any more. Its folder is not touched, for the reset was of a container; the names of its container's volumes are kept for when it is a container again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_block_that_is_no_container_any_more_keeps_its_folder() {
    let s = Scratch::new("stepkind");
    let (_d, e, _p) = daemon(&s.0, DB);
    let base = e.stack().cluster_dir("db").join("base");
    std::fs::create_dir_all(&base).unwrap();
    half_done(&e, &whole(&e));
    let mut said = Vec::new();
    owed::finish(&e, &[], owed::START, &mut |l| said.push(l)).await;
    assert!(said.len() == 2 && base.exists(), "{said:?}");
    assert!(
        said[1].contains("left folder") || said[1].contains(", folder"),
        "{said:?}"
    );
    let kept = Owed {
        folders: Vec::new(),
        ..whole(&e)
    };
    assert_eq!(still_owed(&e), Some(kept));
    owed::finish(&e, &[], owed::START, &mut |l| said.push(l)).await;
    assert!(said.len() == 2 && base.exists(), "{said:?}");
    assert!(!e.get("db").unwrap().off);
}

/// The stack was given another name with a reset of it half done: the container and the volume under the old name go, also
/// when another project has that name by now, for nothing of its own can have started on them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stack_renamed_meanwhile_still_deletes_what_its_record_names() {
    let renamed = DB.replace("\"shop\"", "\"store\"");
    for taken in [false, true] {
        let s = Scratch::new("steprenamed");
        let (_d, e, p) = daemon(&s.0, &renamed);
        half_done(&e, &owes(&e));
        if taken {
            let other = s.0.join("other");
            std::fs::create_dir_all(&other).unwrap();
            std::fs::write(other.join("doze.hcl"), DB).unwrap();
            doze_projects::update(&p.home.join("projects/other"), |r| {
                r.config = other.join("doze.hcl").to_string_lossy().into_owned();
            })
            .unwrap();
        }
        let old = made(OURS, "shop-db", &ours()).to_string();
        let by_name = format!(
            r#"{{"on": "container.inspect", "repeat": true, "when": {{"container": "shop-db"}}, "frames": [{old}]}}"#
        );
        let fake = start(
            &s.0,
            &[
                by_name,
                always("container.inspect", &fault("not-found", "none")),
                on("volume.list", &volumes(&[data(&[OURS])])),
                always("volume.list", &volumes(&[])),
                always("container.stop", &done()),
                always("container.remove", &done()),
                always("volume.remove", &done()),
            ],
        );
        let mut said = Vec::new();
        let all = std::slice::from_ref(&p);
        owed::finish(&e, all, owed::START, &mut |l| said.push(l)).await;
        assert!(said[1].starts_with("finished"), "{said:?}");
        assert_eq!(removed(&fake), ["shop-db-data"], "{said:?}");
        assert_eq!(asked(&fake, "container.remove").len(), 1);
        assert!(!note(&e).exists());
    }
}

/// A block that is no container any more is reset itself, and its folder does not go: the folder is marked again, so
/// no start is on what is left, and the reset that then succeeds puts db back as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_former_containers_own_reset_that_fails_owes_its_folder_again() {
    use std::os::unix::fs::PermissionsExt as _;
    let s = Scratch::new("stepformer");
    let (_d, e, _p) = daemon(&s.0, DB);
    let d = crate::Daemon::at(
        e.clone(),
        Default::default(),
        crate::StackInfo::default(),
        s.0.join("former.sock"),
    );
    let owed = Owed {
        folders: Vec::new(),
        ..owes(&e)
    };
    half_done(&e, &owed);
    let mark = Place::of(&e.stack()).mark("db");
    let held = e.stack().cluster_dir("db").join("held");
    std::fs::create_dir_all(held.join("row")).unwrap();
    let mode = |m| std::fs::set_permissions(&held, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    let r = admin::reset(&d, "db", None).await;
    assert!(!r.ok && e.get("db").unwrap().off, "{}", r.error);
    assert!(
        mark.is_file(),
        "the next daemon would start it on half its data"
    );
    mode(0o700);
    let r = admin::reset(&d, "db", None).await;
    assert!(r.ok, "{}", r.error);
    assert!(!e.get("db").unwrap().off, "left off");
    assert!(!mark.exists());
    assert_eq!(still_owed(&e), Some(owed));
}
