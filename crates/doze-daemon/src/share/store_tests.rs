//! `shares.json`: one that cannot be read is never replaced, and a power cut or a stop at any operation leaves a whole one.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use doze_fs::sim::{Cut, DataCut, NameCut, SimFs};

const DIR: &str = "/s";

fn record(stack: &str, number: u32) -> Record {
    Record {
        stack: stack.into(),
        dir: format!("/code/{stack}"),
        number,
        password: format!("secret{number}"),
        phase: Phase::Wanted,
        why: String::new(),
    }
}

fn shared(image: &str, parts: Vec<Record>) -> Shared {
    Shared {
        image: image.into(),
        parts,
        ..Shared::default()
    }
}

fn add(store: &Store<SimFs>, stack: &str, number: u32) -> Result<(), String> {
    store.change(|users| {
        users
            .entry("db-1".into())
            .or_insert_with(|| shared("db:1", vec![]))
            .parts
            .push(record(stack, number));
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
    add(&store, "shop", 1).unwrap();
    let again = Store::open(fs, Path::new(DIR));
    assert_eq!(again.users().unwrap()["db-1"].parts, [record("shop", 1)]);
}

#[test]
fn one_that_cannot_be_read_stops_everything_and_is_left_as_it_is() {
    let whole = serde_json::to_string(&Users::from([(
        "db-1".into(),
        shared("db:1", vec![record("shop", 1), record("blog", 2)]),
    )]))
    .unwrap();
    let broken = [
        String::new(),
        "{".into(),
        whole[..whole.len() / 2].into(),
        whole.replace("wanted", "wnted"),
        whole.replace("\"number\"", "\"nmber\""),
        whole.replace("\"blog\"", "\"shop\""),
        whole.replace("\"blog\"", "\"bl;og\""),
        whole.replace("\"number\":2", "\"number\":1"),
        whole.replace("\"number\":2", "\"number\":0"),
        whole.replace("secret2", "sec ret2"),
        whole.replace("db-1", "db 1"),
        whole.replace("db:1", "db:latest"),
        whole.replace("db:1", "docker.io/library/db:1"),
        whole.replace("\"parts\"", "\"prts\""),
        format!(
            "{},\"other\":{{\"image\":\"db:1\",\"parts\":[]}}}}",
            &whole[..whole.len() - 1]
        ),
        whole.replace("\"secret2\"", "7"),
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
        assert!(!why.contains("secret"), "{why}");
        assert_eq!(add(&store, "new", 3).unwrap_err(), why);
        assert_eq!(text(&fs), b, "it was changed");
        // Put right, it is read without a restart.
        put(&fs, &whole);
        add(&store, "new", 3).unwrap();
        assert_eq!(store.users().unwrap()["db-1"].parts.len(), 3);
    }
}

/// The process stopped after every single operation of a write, and the power cut in every way at that moment: the file
/// is the old one or the new one, whole, and what a change that succeeded gave out is in it.
#[test]
fn a_write_cut_off_anywhere_leaves_the_old_file_or_the_new_one() {
    for ops in 0..40 {
        let fs = disk();
        let store = Store::open(fs.clone(), Path::new(DIR));
        add(&store, "shop", 1).unwrap();
        fs.halt_after(ops);
        let ok = add(&store, "blog", 2).is_ok();
        for after in cuts()
            .map(|c| fs.power_cut(c))
            .chain([fs.process_restart()])
        {
            let store = Store::open(after, Path::new(DIR));
            let n = store.users().unwrap()["db-1"].parts.len();
            assert!(n == 2 || (n == 1 && !ok), "after {ops}: {n}, said {ok}");
            add(&store, "wiki", 3).unwrap();
        }
    }
}

/// A write that fails gives nothing out that the file has not, and the next one is written whatever it changes.
#[test]
fn after_a_failed_write_what_the_file_has_is_what_counts() {
    for nth in 1..12 {
        let fs = disk();
        let store = Store::open(fs.clone(), Path::new(DIR));
        add(&store, "shop", 1).unwrap();
        fs.fail_any(nth, doze_fs::sim::Failure::Io);
        let ok = add(&store, "blog", 2).is_ok();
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
    add(&store, "shop", 1).unwrap();
    let before = text(&fs);
    let refused: Result<(), String> = store.change(|users| {
        users.clear();
        Err("no".into())
    });
    assert_eq!(refused, Err("no".into()));
    assert!(add(&store, "blog", 1).is_err(), "one number twice");
    assert_eq!(store.users().unwrap()["db-1"].parts.len(), 1);
    assert_eq!(text(&fs), before);
}

#[test]
fn a_record_said_has_no_password() {
    assert!(!format!("{:?}", record("shop", 1)).contains("secret1"));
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
            users.insert("db-1".into(), shared("db:1", vec![record("shop", 1)]));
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

#[test]
fn a_name_is_a_label_and_nothing_else() {
    let long = "a".repeat(63);
    for ok in ["a", "shop", "my-shop-2", "9", &long] {
        name(ok).unwrap();
    }
    let longer = "a".repeat(64);
    let not = [
        "", "-a", "a-", "Shop", "a.b", "a b", "a'b", "a\"b", "$(id)", "a;b", "a`b", "a\nb", "a\0b",
        "é", "../a", &longer,
    ];
    for no in not {
        assert!(name(no).is_err(), "{no:?}");
    }
}
