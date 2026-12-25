#![allow(clippy::unwrap_used)]
use super::*;

thread_local! {
    /// What was flushed to the disk, in order.
    pub(super) static KEPT: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(unix)]
fn flushed() -> Vec<PathBuf> {
    KEPT.with_borrow_mut(std::mem::take)
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("dzrn-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn place(d: &Path, project: &str) -> Place {
    std::fs::create_dir_all(d.join(project)).unwrap();
    Place {
        home: d.join("home"),
        project: d.join(project),
        clusters: d.join("home/projects").join(project).join("clusters"),
    }
}

fn owed(p: &Place) -> Owed {
    Owed {
        folders: vec![p.data("db")],
        containers: vec!["shop-db".into()],
        volumes: vec!["shop-db-data".into()],
        stacks: vec!["shop".into()],
        empty: true,
    }
}

#[test]
fn a_record_reads_back_and_one_with_a_part_missing_owes_nothing_that_is_known() {
    let d = scratch("read");
    let p = place(&d, "a");
    let path = p.record("shop-db");
    p.write(&path, "db", &owed(&p)).unwrap();
    let got = p.owing("db", Some("shop-db")).record.unwrap();
    assert_eq!((got.whose, &got.owed), (Whose::Ours, &owed(&p)));
    let whole: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for key in whole.as_object().unwrap().keys() {
        let mut part = whole.clone();
        part.as_object_mut().unwrap().remove(key);
        std::fs::write(&path, part.to_string()).unwrap();
        let got = p.owing("db", Some("shop-db")).record.unwrap();
        assert_eq!(
            (got.whose, got.owed),
            (Whose::Unread, Owed::default()),
            "{key}"
        );
        assert!(
            p.barred("db", Some("shop-db"))
                .unwrap()
                .contains("does not read")
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// Another project reads the record from a folder of its own.
#[test]
fn a_record_names_the_whole_path_of_its_project() {
    let cfg = doze_config::Config::default();
    let place = Place::declared(&cfg);
    assert_eq!(place.project, std::env::current_dir().unwrap());
}

/// Whose it is decides who may delete by it, and it is in the way of all who have the container.
#[test]
fn a_record_is_the_projects_that_asked_until_that_one_is_gone() {
    let d = scratch("whose");
    let (a, b) = (place(&d, "a"), place(&d, "b"));
    a.write(&a.record("shop-db"), "db", &owed(&a)).unwrap();
    let whose = |p: &Place, c: &str| p.owing("db", Some(c)).record.map(|r| r.whose);
    assert_eq!(whose(&a, "shop-db"), Some(Whose::Ours));
    assert_eq!(whose(&b, "shop-db"), Some(Whose::Another(d.join("a"))));
    // Renamed since: a's to finish by who asked, and in the way of nothing that has another name.
    assert_eq!(whose(&a, "store-db"), None);
    assert_eq!(a.barred("db", Some("store-db")), None);
    let old = |p: &Place, c: &str| p.of_old_names("db", Some(c)).len();
    assert_eq!((old(&a, "store-db"), old(&a, "shop-db")), (1, 0));
    assert_eq!(old(&b, "store-db"), 0);
    assert!(!b.owing("db", Some("shop-db")).may_finish());
    std::fs::rename(d.join("a"), d.join("c")).unwrap();
    assert_eq!(whose(&b, "shop-db"), Some(Whose::Successor));
    assert!(b.owing("db", Some("shop-db")).may_finish());
    // A block that is no container has nothing of another project's in its way.
    assert_eq!(b.barred("db", None), None);
    let _ = std::fs::remove_dir_all(&d);
}

/// doze.hcl puts doze's home, or the data, in the project's folder: what is written there may be a copy.
#[test]
fn what_lies_in_the_projects_folder_stops_the_block_and_is_no_permission() {
    let d = scratch("inside");
    let p = Place {
        home: d.join("a/home"),
        project: d.join("a"),
        clusters: d.join("a/data/clusters"),
    };
    p.write_mark("api").unwrap();
    p.write(&p.record("shop-db"), "db", &owed(&p)).unwrap();
    for (block, container) in [("api", None), ("db", Some("shop-db"))] {
        assert!(!p.owing(block, container).may_finish(), "{block}");
        let why = p.barred(block, container).unwrap();
        assert!(why.contains("may have come with a copy"), "{why}");
    }
    let old = p.of_old_names("db", Some("store-db"));
    assert!(old.is_empty(), "nor under another stack name");
    let _ = std::fs::remove_dir_all(&d);
}

/// Nor does it bring back a folder that went, once nothing says that it was to go.
#[cfg(unix)]
#[tokio::test]
async fn what_a_reset_deleted_is_gone_for_good_before_its_mark_is() {
    let d = scratch("gone");
    let e = doze_engine::Engine::builder("t", d.join("home/projects/a"))
        .home(d.join("home"))
        .state_file(d.join("a/.doze/state.json"))
        .service(doze_engine::Service::process(
            "db",
            doze_engine::ProcessSpec::new(["/bin/sleep", "600"], &d),
        ))
        .build()
        .unwrap();
    let place = Place::of(&e.stack());
    std::fs::create_dir_all(place.data("db").join("base")).unwrap();
    flushed();
    let wipe = crate::wipe::Wipe {
        engine: &e,
        name: "db",
        container: None,
        agreed: &[],
        asked_now: true,
    };
    wipe.run().unwrap();
    let (clusters, new) = (&place.clusters, place.clusters.join("db.resetting.new"));
    let written = [&new, clusters, &d.join("home/projects/a")];
    let all = flushed();
    let all: Vec<&PathBuf> = all.iter().collect();
    assert_eq!(
        all,
        [&written[..], &[clusters, clusters]].concat(),
        "its going, then the mark's"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The shared stack is a project in doze's home, with its home above it: a reset cut short there is finished as any other.
#[test]
fn a_record_of_a_shared_container_is_not_taken_for_a_copy() {
    let d = scratch("shared");
    let p = Place {
        home: d.clone(),
        project: d.join("shared"),
        clusters: d.join("projects/shared-1/clusters"),
    };
    p.write_mark("db").unwrap();
    p.write(&p.record("shared.db"), "db", &owed(&p)).unwrap();
    assert!(p.owing("db", Some("shared.db")).may_finish());
    let _ = std::fs::remove_dir_all(&d);
}

/// Each step is on the disk before the next: the text before it has its name, the name before anything is deleted, and
/// its going before the reset is said to be done.
#[cfg(unix)]
#[test]
fn a_power_cut_loses_no_record_and_brings_none_back() {
    let d = scratch("kept");
    let p = place(&d, "a");
    let (path, dir) = (p.record("shop-db"), d.join("home/resets"));
    flushed();
    p.write(&path, "db", &owed(&p)).unwrap();
    assert_eq!(
        flushed(),
        [dir.join("shop-db.json.new"), dir.clone(), d.join("home")]
    );
    // Replaced, never written over: the earlier one is whole under another name.
    std::fs::hard_link(&path, d.join("earlier")).unwrap();
    p.write(&path, "db", &Owed::default()).unwrap();
    let earlier = std::fs::read_to_string(d.join("earlier")).unwrap();
    assert!(earlier.contains("shop-db-data"), "{earlier}");
    flushed();
    remove(&path).unwrap();
    assert_eq!(flushed(), [dir]);
    assert!(remove(&path).is_ok(), "gone already");
    let _ = std::fs::remove_dir_all(&d);
}
