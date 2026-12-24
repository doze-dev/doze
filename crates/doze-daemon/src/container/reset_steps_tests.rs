//! The table of `crate::reset_note`, row by row: each step of a reset at which the daemon can die, what is on disk and in
//! the engine then, and what the next start does. A second start finds nothing left to do.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::reset_tests::*;
use crate::{admin, resets_owed as owed};
use doze_containers_client::fake::FakeEngine;
use doze_engine::Engine;
use serde_json::json;
use std::path::Path;

/// The note of a whole reset of these tests' db, as the reset itself writes it.
const WHOLE: &str = r#"{"containers":["shop-db"],"folder":true,"stacks":["shop"],"volumes":["shop-db-data","a11a000000000000000000000000000000000000000000000000000000000000"]}"#;

/// Where the daemon died: what is there, and what the next start deletes.
struct Row {
    dies: &'static str,
    note: Option<&'static str>,
    container: bool,
    volumes: &'static [&'static str],
    folder: bool,
    /// `migrate` was told already that db's data is new.
    told: bool,
    /// The next start: the volumes it removes, or `None` when it has no reset to finish.
    finishes: Option<&'static [&'static str]>,
}

const BOTH: &[&str] = &["shop-db-data", DRAWN];

const TABLE: [Row; 9] = [
    row("before the note is written", None, true, BOTH, true, None),
    row(
        "after the note is written",
        Some(WHOLE),
        true,
        BOTH,
        true,
        Some(BOTH),
    ),
    // Stopped or not, the engine has it.
    row(
        "after the container stopped",
        Some(WHOLE),
        true,
        BOTH,
        true,
        Some(BOTH),
    ),
    row(
        "after the container went",
        Some(WHOLE),
        false,
        BOTH,
        true,
        Some(BOTH),
    ),
    row(
        "between two volumes",
        Some(WHOLE),
        false,
        &[DRAWN],
        true,
        Some(&[DRAWN]),
    ),
    row(
        "after the volumes went",
        Some(WHOLE),
        false,
        &[],
        true,
        Some(&[]),
    ),
    row(
        "after the folder went",
        Some(WHOLE),
        false,
        &[],
        false,
        Some(&[]),
    ),
    Row {
        told: true,
        ..row(
            "after the tasks were told",
            Some(WHOLE),
            false,
            &[],
            false,
            Some(&[]),
        )
    },
    Row {
        told: true,
        ..row("after the note went", None, false, &[], false, None)
    },
];

const fn row(
    dies: &'static str,
    note: Option<&'static str>,
    container: bool,
    volumes: &'static [&'static str],
    folder: bool,
    finishes: Option<&'static [&'static str]>,
) -> Row {
    Row {
        dies,
        note,
        container,
        volumes,
        folder,
        told: false,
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
            std::fs::create_dir_all(folder.join("base")).unwrap();
        }
        ran(&e, "migrate");
        if r.told {
            e.data_is_new("db").unwrap();
        }
        if let Some(text) = r.note {
            half_done(&e, text);
        }
        let fake = engine_of(&s.0, r);
        let mut said = Vec::new();
        for _ in 0..2 {
            let all = std::slice::from_ref(&p);
            owed::finish(&e, all, owed::START, &mut |l| said.push(l)).await;
        }
        assert!(!note(&e).exists(), "{dies}: the note is left");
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

/// The table's note is the one a reset writes, before it asks the engine for anything that deletes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_note_is_whole_before_the_first_thing_goes() {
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
    assert_eq!(std::fs::read_to_string(note(&e)).unwrap(), WHOLE);
    assert!(asked(&fake, "container.remove").is_empty());
}

/// The table's last rows: db is no container any more. Its folder goes once, and is not touched after it has filled
/// again; the names of its container's volumes are kept for when it is a container again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_block_that_is_no_container_any_more_starts_once_its_folder_went() {
    let s = Scratch::new("stepkind");
    let (_d, e, _p) = daemon(&s.0, DB);
    let base = e.stack().cluster_dir("db").join("base");
    std::fs::create_dir_all(&base).unwrap();
    half_done(&e, WHOLE);
    let mut said = Vec::new();
    owed::finish(&e, &[], owed::START, &mut |l| said.push(l)).await;
    assert!(said.len() == 2 && !base.exists(), "{said:?}");
    let kept = WHOLE.replace("true", "false");
    assert_eq!(std::fs::read_to_string(note(&e)).unwrap(), kept);
    std::fs::create_dir_all(&base).unwrap();
    owed::finish(&e, &[], owed::START, &mut |l| said.push(l)).await;
    assert!(said.len() == 2 && base.exists(), "{said:?}");
    assert!(!e.get("db").unwrap().off);
}

/// The project's folder is moved with a reset of it half done: the note goes with it, as the record of which tasks ran
/// does, though its data folder under doze's home is another by then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_that_is_moved_takes_its_unfinished_reset_with_it() {
    let s = Scratch::new("stepmoved");
    let (before, after) = (s.0.join("before"), s.0.join("after"));
    std::fs::create_dir_all(&before).unwrap();
    let (_d, e, _p) = daemon(&before, DB);
    ran(&e, "migrate");
    half_done(&e, NOTE);
    assert!(note(&e).starts_with(&before), "{}", note(&e).display());
    let slug = |dir: &Path| planner(dir, DB).want.resetting.clone();
    assert_ne!(slug(&before), slug(&after));
    std::fs::rename(&before, &after).unwrap();
    let (_d, e, p) = daemon(&after, DB);
    let there = row("moved", None, false, &["shop-db-data"], false, None);
    let fake = engine_of(&after, &there);
    let mut said = Vec::new();
    let all = std::slice::from_ref(&p);
    owed::finish(&e, all, owed::START, &mut |l| said.push(l)).await;
    assert!(said[1].starts_with("finished"), "{said:?}");
    assert_eq!(removed(&fake), ["shop-db-data"], "{said:?}");
    assert_eq!(stale(&e), "db's data is new");
}

/// The stack was given another name with a reset of it half done: the container and the volume under the old name go.
/// Once another project has that name they are left, and the line at the start names them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stack_renamed_meanwhile_still_deletes_what_its_note_names() {
    let renamed = DB.replace("\"shop\"", "\"store\"");
    for taken in [false, true] {
        let s = Scratch::new("steprenamed");
        let (_d, e, p) = daemon(&s.0, &renamed);
        half_done(&e, NOTE);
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
        let there = volumes(&[data(&[OURS])]);
        let after = if taken { there.clone() } else { volumes(&[]) };
        let fake = start(
            &s.0,
            &[
                by_name,
                always("container.inspect", &fault("not-found", "none")),
                on("volume.list", &there),
                always("volume.list", &after),
                always("container.stop", &done()),
                always("container.remove", &done()),
                always("volume.remove", &done()),
            ],
        );
        let mut said = Vec::new();
        let all = std::slice::from_ref(&p);
        owed::finish(&e, all, owed::START, &mut |l| said.push(l)).await;
        assert!(said[1].starts_with("finished"), "{said:?}");
        let gone: &[&str] = if taken { &[] } else { &["shop-db-data"] };
        assert_eq!(removed(&fake), gone, "{said:?}");
        assert_eq!(asked(&fake, "container.remove").len(), gone.len());
        let left = said[1].contains("left container shop-db (the project in ")
            && said[1].contains("volume shop-db-data (the project in ");
        assert_eq!(left, taken, "{said:?}");
        assert!(!note(&e).exists());
    }
}

/// A block that is no container any more is reset itself, and its folder does not go: the note owes the folder again, so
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
    half_done(&e, &NOTE.replace("true", "false"));
    let held = e.stack().cluster_dir("db").join("held");
    std::fs::create_dir_all(held.join("row")).unwrap();
    let mode = |m| std::fs::set_permissions(&held, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    let r = admin::reset(&d, "db", None).await;
    assert!(!r.ok && e.get("db").unwrap().off, "{}", r.error);
    let owed = crate::reset_note::read(&note(&e)).unwrap();
    assert!(
        owed.folder,
        "the next daemon would start it on half its data"
    );
    mode(0o700);
    let r = admin::reset(&d, "db", None).await;
    assert!(r.ok, "{}", r.error);
    assert!(!e.get("db").unwrap().off, "left off");
    assert!(!crate::reset_note::read(&note(&e)).unwrap().folder);
}
