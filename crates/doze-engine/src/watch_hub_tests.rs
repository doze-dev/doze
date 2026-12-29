//! The hub: with the system telling (real files, real time), and with looks on a timer (the clock is paused: a look is a
//! blocking task, which holds the paused clock until it is done, so an edit between two looks lands in a known one).
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use std::path::Path;

fn write(p: &Path, body: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

fn set(dir: &Path, globs: &[&str]) -> Vec<Set> {
    vec![Set {
        dir: dir.to_path_buf(),
        globs: globs.iter().map(|g| (*g).to_string()).collect(),
    }]
}

type Seen = Arc<Mutex<Vec<PathBuf>>>;

fn noting(seen: &Seen) -> React {
    let seen = seen.clone();
    Box::new(move |p| lock(&seen).push(p))
}

fn count(seen: &Seen) -> usize {
    lock(seen).len()
}

/// One watched folder with `main.go` in it, and the changes that are reported there.
fn watched() -> (tempfile::TempDir, PathBuf, Seen, Vec<Set>) {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("main.go");
    write(&file, "package main");
    let sets = set(t.path(), &["*.go"]);
    (t, file, Seen::default(), sets)
}

/// Whether the system tells here; where it does not, what is true with it is true only much later.
const TOLD: bool = cfg!(any(target_os = "macos", target_os = "linux"));

/// Long enough for the first look, and for a change to be reported.
async fn a_while() {
    tokio::time::sleep(if TOLD { SETTLE * 6 } else { INTERVAL * 4 }).await;
}

/// Each way in which files are saved is one change, reported once: a burst over two files, a write that is followed by
/// another before it has settled, a new file renamed over the old, a folder moved in with files in it, a removal.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_way_of_saving_is_one_change() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().to_path_buf();
    let main = dir.join("main.go");
    write(&main, "package main");
    write(&dir.join("notes.txt"), "not watched");
    let (hub, seen) = (Hub::new(), Seen::default());
    let watching = hub.watch(set(&dir, &["**/*.go"]), noting(&seen));
    a_while().await;
    write(&dir.join("notes.txt"), "edited, but not matched");
    a_while().await;
    assert_eq!(count(&seen), 0, "a file outside the globs was reported");

    for i in 0..5 {
        write(&main, &format!("package main // {i}"));
        write(&dir.join("sub/x.go"), "package sub");
    }
    a_while().await;
    assert_eq!(count(&seen), 1, "a burst: {:?}", lock(&seen));

    write(&main, "package");
    tokio::time::sleep(SETTLE / 4).await;
    write(&main, "package main // whole");
    a_while().await;
    assert_eq!(count(&seen), 2, "two writes: {:?}", lock(&seen));

    write(&dir.join("main.go.tmp"), "package main // renamed");
    std::fs::rename(dir.join("main.go.tmp"), &main).unwrap();
    a_while().await;
    assert_eq!(count(&seen), 3, "a rename: {:?}", lock(&seen));

    let other = tempfile::tempdir().unwrap();
    write(&other.path().join("lib/deep/y.go"), "package deep");
    std::fs::rename(other.path().join("lib"), dir.join("lib")).unwrap();
    a_while().await;
    assert_eq!(count(&seen), 4, "a folder moved in: {:?}", lock(&seen));
    // What came in is watched too.
    write(&dir.join("lib/deep/y.go"), "package deep // edited");
    a_while().await;
    assert_eq!(count(&seen), 5, "an edit in it: {:?}", lock(&seen));

    std::fs::remove_file(&main).unwrap();
    a_while().await;
    assert_eq!(count(&seen), 6, "a removal: {:?}", lock(&seen));
    assert!(lock(&seen)[5].ends_with("main.go"));
    drop(watching);
}

/// A folder that the glob names and that is not there yet is watched once it is made, and again after it was removed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_comes_later_is_watched() {
    let t = tempfile::tempdir().unwrap();
    let (hub, seen) = (Hub::new(), Seen::default());
    let _watching = hub.watch(set(t.path(), &["gen/api/*.go"]), noting(&seen));
    a_while().await;
    for round in 1..=2 {
        write(&t.path().join("gen/api/a.go"), "package api");
        a_while().await;
        assert_eq!(count(&seen), round * 3 - 2, "made: {:?}", lock(&seen));
        write(&t.path().join("gen/api/a.go"), "package api // edited");
        a_while().await;
        assert_eq!(count(&seen), round * 3 - 1, "edited: {:?}", lock(&seen));
        std::fs::remove_dir_all(t.path().join("gen")).unwrap();
        a_while().await;
        assert_eq!(count(&seen), round * 3, "removed: {:?}", lock(&seen));
    }
}

/// Edits that go on are one change, reported once they stop, and by a look or two: the files are not looked at while
/// nothing happens, nor for a file that no glob matches.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_is_reported_when_the_files_are_quiet_and_nothing_looks_until_then() {
    let (t, file, seen, sets) = watched();
    let hub = Hub::new();
    let _watching = hub.watch(sets, noting(&seen));
    a_while().await;
    for i in 0..10 {
        // A longer body each time, so the size alone tells every look that it changed.
        write(&file, &format!("package main {}", "/".repeat(i + 1)));
        tokio::time::sleep(SETTLE / 4).await;
    }
    assert_eq!(count(&seen), 0, "reported while still changing");
    a_while().await;
    assert_eq!(count(&seen), 1);
    if TOLD {
        let told = hub.stir.last();
        write(&t.path().join("app.log"), "a line");
        a_while().await;
        assert_eq!(hub.stir.last(), told, "a file beside it is no reason");
    }
}

/// Files behind a link are noticed where they are.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_behind_a_link_is_a_change() {
    let (t, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    write(&other.path().join("one.env"), "A=1");
    std::os::unix::fs::symlink(other.path().join("one.env"), t.path().join(".env")).unwrap();
    let (hub, seen) = (Hub::new(), Seen::default());
    let _watching = hub.watch(set(t.path(), &[".env"]), noting(&seen));
    a_while().await;
    write(&other.path().join("one.env"), "A=1\nB=2");
    a_while().await;
    assert_eq!(*lock(&seen), [t.path().join(".env")]);
}

/// Two watchers of the same files share one hub: one change reaches each once; with both gone the hub's task ends, and a
/// new watcher starts it again.
#[tokio::test(start_paused = true)]
async fn one_hub_serves_every_watcher_and_ends_with_the_last() {
    let (_t, file, a, sets) = watched();
    let b = Seen::default();
    let hub = Hub::that_asks(false);
    let wa = hub.watch(sets.clone(), noting(&a));
    let wb = hub.watch(sets.clone(), noting(&b));
    // The baselines are taken at once, on the poke.
    tokio::time::sleep(INTERVAL / 2).await;
    write(&file, "package main // edited");
    tokio::time::sleep(INTERVAL * 4).await;
    assert_eq!((count(&a), count(&b)), (1, 1));
    drop((wa, wb));
    tokio::time::sleep(INTERVAL * 4).await;
    assert!(!hub.lock().running, "no watcher, no task");
    let wc = hub.watch(sets, noting(&a));
    tokio::time::sleep(INTERVAL / 2).await;
    write(&file, "package main // edited again");
    tokio::time::sleep(INTERVAL * 4).await;
    assert_eq!(count(&a), 2, "a new watcher started it again");
    drop(wc);
}

/// On the timer: nothing while the files go on changing, one report once a look finds no further change, and a change
/// after a long quiet a few intervals late at most.
#[tokio::test(start_paused = true)]
async fn looks_on_a_timer_report_a_change_once_it_is_over() {
    let (_t, file, seen, sets) = watched();
    let hub = Hub::that_asks(false);
    let _watching = hub.watch(sets, noting(&seen));
    tokio::time::sleep(INTERVAL / 2).await;
    for i in 0..4 {
        write(&file, &format!("package main {}", "/".repeat(i + 1)));
        tokio::time::sleep(INTERVAL).await;
    }
    assert_eq!(count(&seen), 0, "reported while still changing");
    tokio::time::sleep(INTERVAL * 2).await;
    assert_eq!(count(&seen), 1, "reported once quiet");
    tokio::time::sleep(INTERVAL * 100).await;
    write(&file, "package main // after a long quiet");
    tokio::time::sleep(INTERVAL * 5).await;
    assert_eq!(count(&seen), 2);
}

/// A glob two watchers share is looked at once: market's apps all watch `platform/**/*.go` beside globs of their own.
#[tokio::test]
async fn a_shared_glob_is_walked_once() {
    let hub = Hub::that_asks(false);
    let at = Path::new("/nonexistent");
    let _a = hub.watch(
        set(at, &["a/**/*.go", "platform/**/*.go"]),
        Box::new(|_| {}),
    );
    let _b = hub.watch(
        set(at, &["b/**/*.go", "platform/**/*.go"]),
        Box::new(|_| {}),
    );
    let globs: Vec<String> = hub.wanted().unwrap().into_iter().map(|g| g.1).collect();
    assert_eq!(globs, ["a/**/*.go", "platform/**/*.go", "b/**/*.go"]);
}

/// Looks fall on the engine's grid: on a multiple of their gap after the epoch, never earlier than asked, so a quiet look
/// falls on an instant a busy one would.
#[test]
fn looks_are_aligned_to_the_engines_grid() {
    let epoch = Instant::now();
    let s = Duration::from_secs;
    let ms = Duration::from_millis;
    assert_eq!(aligned(epoch + ms(1300), s(1), epoch), epoch + s(2));
    assert_eq!(
        aligned(epoch + s(2), s(1), epoch),
        epoch + s(2),
        "on the grid stays"
    );
    assert_eq!(aligned(epoch + ms(3100), s(3), epoch), epoch + s(6));
    // Before the epoch (cannot happen, but must not panic or go back): the epoch itself.
    assert_eq!(aligned(epoch, s(3), epoch), epoch);
}

/// A look that took a few milliseconds (or woke a little late) is still followed a gap later, not two: the next look
/// steps from the instant this one was due. One that ran past its successor's instant goes to the next point.
#[test]
fn a_slow_look_does_not_skip_a_gap() {
    let epoch = Instant::now();
    let s = Duration::from_secs;
    let ms = Duration::from_millis;
    let due = epoch + s(1);
    assert_eq!(next_look(due, due + ms(5), s(1), epoch), epoch + s(2));
    assert_eq!(
        next_look(epoch + s(3), epoch + ms(3020), s(3), epoch),
        epoch + s(6)
    );
    assert_eq!(next_look(due, due + ms(1500), s(1), epoch), epoch + s(3));
    // A poke between grid points: the next look is the first grid point a gap or more on.
    assert_eq!(
        next_look(epoch + ms(400), epoch + ms(410), s(1), epoch),
        epoch + s(2)
    );
}

/// A watcher that comes while a look is under way is not handed that look (its globs were not in it): its baseline is the
/// next look, so nothing it watches reads as added and its app is not restarted for nothing.
#[tokio::test]
async fn a_watcher_added_during_a_look_waits_for_the_next() {
    let (_t, _, first, sets) = watched();
    let other = tempfile::tempdir().unwrap();
    write(&other.path().join("lib.go"), "package lib");
    let late = Seen::default();
    let hub = Hub::that_asks(false);
    // Drive the looks by hand: no task of the hub's own.
    hub.lock().running = true;
    let looked = || look(&hub.wanted().unwrap(), None, &hub.stir).0;
    let _a = hub.watch(sets, noting(&first));
    let in_flight = looked();
    let _b = hub.watch(set(other.path(), &["*.go"]), noting(&late));
    assert_eq!(
        hub.take(&in_flight, None),
        (INTERVAL, false),
        "the newcomer is looked at again in an interval"
    );
    for _ in 0..3 {
        hub.take(&looked(), None);
    }
    assert_eq!((count(&first), count(&late)), (0, 0));
}

/// A look for a new watcher that comes upon another's file in the middle of a save does not report it: that is for the
/// look after it has settled.
#[tokio::test]
async fn half_a_save_is_not_reported_by_a_look_for_another_watcher() {
    let (_t, file, seen, sets) = watched();
    let hub = Hub::that_asks(false);
    hub.lock().running = true;
    let _a = hub.watch(sets, noting(&seen));
    let looked = || look(&hub.wanted().unwrap(), None, &hub.stir).0;
    hub.take(&looked(), Some(false));
    write(&file, "pack");
    assert!(hub.take(&looked(), Some(false)).1, "it is settling");
    assert_eq!(count(&seen), 0);
    write(&file, "package main // saved");
    assert!(!hub.take(&looked(), Some(true)).1);
    assert_eq!(count(&seen), 1);
}
