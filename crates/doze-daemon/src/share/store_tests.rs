//! `shares.json`: one that cannot be read is never replaced, and a power cut or a stop at any operation leaves a whole one.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::share::fake::{SECRET, settings};
use doze_fs::sim::{Cut, DataCut, NameCut, SimFs};

const DIR: &str = "/s";
/// Where the projects are: a whole path needs its drive on Windows.
const CODE: &str = if cfg!(windows) { "C:/code" } else { "/code" };

fn project(name: &str) -> ShareProject {
    ShareProject {
        name: name.into(),
        dir: format!("{CODE}/{name}"),
    }
}

fn shared(image: &str, projects: Vec<ShareProject>) -> Shared {
    Shared {
        settings: serde_json::from_value(settings(image, 5000)).unwrap(),
        projects,
        ..Shared::default()
    }
}

fn add(store: &Store<SimFs>, name: &str) -> Result<(), String> {
    store.change(|users| {
        users
            .entry("db-1".into())
            .or_insert_with(|| shared("db:1", vec![]))
            .projects
            .push(project(name));
        Ok(())
    })
}

fn disk() -> SimFs {
    let fs = SimFs::new();
    fs.create_dir(Path::new(DIR)).unwrap();
    fs.sync_dir(Path::new("/")).unwrap();
    fs
}

/// Every way for the power to go, with a few choices for those that have some.
fn cuts() -> impl Iterator<Item = Cut> {
    use DataCut::{Drop, Keep, Pages, Prefix, Zero};
    let datas = [Drop, Keep, Zero, Prefix, Pages];
    let names = [NameCut::Durable, NameCut::Volatile, NameCut::Random];
    datas.into_iter().flat_map(move |data| {
        names
            .into_iter()
            .flat_map(move |names| (0..4).map(move |seed| Cut { data, names, seed }))
    })
}

fn put(fs: &SimFs, text: &str) {
    doze_fs::fs::write_durably(fs, &Path::new(DIR).join(FILE), text.as_bytes()).unwrap();
}

fn text(fs: &SimFs) -> String {
    String::from_utf8(fs.contents(&Path::new(DIR).join(FILE)).unwrap()).unwrap()
}

#[test]
fn no_file_is_nobody_and_a_change_is_there_when_it_is_read_again() {
    let fs = disk();
    let store = Store::open(fs.clone(), Path::new(DIR));
    assert!(store.users().unwrap().is_empty());
    add(&store, "shop").unwrap();
    let again = Store::open(fs, Path::new(DIR));
    assert_eq!(again.users().unwrap()["db-1"].projects, [project("shop")]);
}

#[test]
fn one_that_cannot_be_read_stops_everything_and_is_left_as_it_is() {
    let whole = serde_json::to_string(&Users::from([(
        "db-1".into(),
        shared("db:1", vec![project("shop"), project("blog")]),
    )]))
    .unwrap();
    let broken = [
        String::new(),
        "{".into(),
        whole[..whole.len() / 2].into(),
        whole.replace("\"projects\"", "\"prjects\""),
        whole.replace("\"settings\"", "\"sttings\""),
        whole.replace("/code/blog", "/code/shop"),
        whole.replace("/code/blog", "code/blog"),
        whole.replace("db-1", "db 1"),
        whole.replace("\"projects\"", "\"shut\":{\"quiet\":[]},\"projects\""),
    ];
    for b in broken {
        let fs = disk();
        put(&fs, &b);
        let store = Store::open(fs.clone(), Path::new(DIR));
        let why = store.users().unwrap_err();
        assert!(
            why.contains("shares.json") && why.contains("cannot be read"),
            "{why}"
        );
        assert!(!why.contains(SECRET), "{why}");
        assert_eq!(add(&store, "new").unwrap_err(), why);
        assert_eq!(text(&fs), b, "it was changed");
        // Put right, it is read without a restart.
        put(&fs, &whole);
        add(&store, "new").unwrap();
        assert_eq!(store.users().unwrap()["db-1"].projects.len(), 3);
    }
}

/// The process stopped after every single operation of a write, and the power cut in every way at that moment: the file
/// is the old one or the new one, whole, and what a change that succeeded gave out is in it.
#[test]
fn a_write_cut_off_anywhere_leaves_the_old_file_or_the_new_one() {
    for ops in 0..40 {
        let fs = disk();
        let store = Store::open(fs.clone(), Path::new(DIR));
        add(&store, "shop").unwrap();
        fs.halt_after(ops);
        let ok = add(&store, "blog").is_ok();
        for after in cuts()
            .map(|c| fs.power_cut(c))
            .chain([fs.process_restart()])
        {
            let store = Store::open(after, Path::new(DIR));
            let n = store.users().unwrap()["db-1"].projects.len();
            assert!(n == 2 || (n == 1 && !ok), "after {ops}: {n}, said {ok}");
            add(&store, "wiki").unwrap();
        }
    }
}

/// A write that fails gives nothing out that the file has not, and the next one is written whatever it changes.
#[test]
fn after_a_failed_write_what_the_file_has_is_what_counts() {
    for nth in 1..12 {
        let fs = disk();
        let store = Store::open(fs.clone(), Path::new(DIR));
        add(&store, "shop").unwrap();
        fs.fail_any(nth, doze_fs::sim::Failure::Io);
        let ok = add(&store, "blog").is_ok();
        fs.clear_faults();
        let held = store.users().unwrap();
        let read = Store::open(fs.clone(), Path::new(DIR)).users().unwrap();
        assert_eq!(held, read, "{nth}, {ok}");
        store.change(|_| Ok(())).unwrap();
        for cut in cuts() {
            let kept = Store::open(fs.power_cut(cut), Path::new(DIR));
            assert_eq!(kept.users().unwrap(), held, "{nth}, {ok}, {cut:?}");
        }
    }
}

#[test]
fn a_change_that_is_refused_changes_nothing() {
    let fs = disk();
    let store = Store::open(fs.clone(), Path::new(DIR));
    add(&store, "shop").unwrap();
    let before = text(&fs);
    let refused: Result<(), String> = store.change(|users| {
        users.clear();
        Err("no".into())
    });
    assert_eq!(refused, Err("no".into()));
    assert!(add(&store, "shop").is_err(), "one project twice");
    assert_eq!(store.users().unwrap()["db-1"].projects.len(), 1);
    assert_eq!(text(&fs), before);
}

#[test]
fn a_record_said_has_no_value_of_env() {
    let one = shared("db:1", vec![project("shop")]);
    assert!(!format!("{one:?}").contains(SECRET));
    assert!(serde_json::to_string(&one).unwrap().contains(SECRET));
}

#[cfg(unix)]
#[test]
fn only_its_owner_may_read_it() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("dzd-shares-mode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // One left half-written, and open to everybody.
    let tmp = dir.join("shares.json.tmp");
    std::fs::write(&tmp, "half").unwrap();
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)).unwrap();
    let store = Store::open(RealFs, &dir);
    store
        .change(|users| {
            users.insert("db-1".into(), shared("db:1", vec![project("shop")]));
            Ok(())
        })
        .unwrap();
    let mode = std::fs::metadata(dir.join(FILE))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(!tmp.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
