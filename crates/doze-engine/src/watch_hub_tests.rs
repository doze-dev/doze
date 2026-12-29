//! The hub: with the system telling (real files, real time), and with looks on a timer (the clock is paused: a look is a
//! blocking task, which holds the paused clock until it is done, so an edit between two looks lands in a known one).
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::watch::LONGEST;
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

type Noted = Arc<Mutex<Vec<PathBuf>>>;

fn noting(seen: &Noted) -> React {
    let seen = seen.clone();
    Box::new(move |paths| lock(&seen).extend(paths.into_iter().next().map(|p| p.path)))
}

fn count(seen: &Noted) -> usize {
    lock(seen).len()
}

/// One watched folder with `main.go` in it, and the changes that are reported there.
fn watched() -> (tempfile::TempDir, PathBuf, Noted, Vec<Set>) {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("main.go");
    write(&file, "package main");
    let sets = set(t.path(), &["*.go"]);
    (t, file, Noted::default(), sets)
}

/// Whether the system tells here; where it does not, what is true with it is true only much later.
const TOLD: bool = cfg!(any(target_os = "macos", target_os = "linux"));

/// Long enough for the first look, and for a change to be reported.
async fn a_while() {
    tokio::time::sleep(if TOLD { SETTLE * 6 } else { INTERVAL * 4 }).await;
}

/// The one change that is reported of what was written since `began`. Writes that a busy machine took longer over than a
/// change takes to settle may be more than one.
async fn one_change(seen: &Noted, began: Instant) -> PathBuf {
    let took = began.elapsed();
    a_while().await;
    let got = std::mem::take(&mut *lock(seen));
    assert!(
        got.len() == 1 || took > SETTLE / 2 && !got.is_empty(),
        "{took:?}: {got:?}"
    );
    got[0].clone()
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
    let (hub, seen) = (Hub::new(), Noted::default());
    let watching = hub.watch(set(&dir, &["**/*.go"]), noting(&seen));
    a_while().await;
    write(&dir.join("notes.txt"), "edited, but not matched");
    a_while().await;
    assert_eq!(count(&seen), 0, "a file outside the globs was reported");

    let began = Instant::now();
    for i in 0..5 {
        write(&main, &format!("package main // {i}"));
        write(&dir.join("sub/x.go"), "package sub");
    }
    one_change(&seen, began).await;

    let began = Instant::now();
    write(&main, "package");
    tokio::time::sleep(SETTLE / 4).await;
    write(&main, "package main // whole");
    one_change(&seen, began).await;

    write(&dir.join("main.go.tmp"), "package main // renamed");
    std::fs::rename(dir.join("main.go.tmp"), &main).unwrap();
    one_change(&seen, Instant::now()).await;

    let other = tempfile::tempdir().unwrap();
    write(&other.path().join("lib/deep/y.go"), "package deep");
    std::fs::rename(other.path().join("lib"), dir.join("lib")).unwrap();
    one_change(&seen, Instant::now()).await;
    // What came in is watched too.
    write(&dir.join("lib/deep/y.go"), "package deep // edited");
    one_change(&seen, Instant::now()).await;

    std::fs::remove_file(&main).unwrap();
    assert!(one_change(&seen, Instant::now()).await.ends_with("main.go"));
    drop(watching);
}

/// A folder that the glob names and that is not there yet is watched once it is made, and again after it was removed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_comes_later_is_watched() {
    let t = tempfile::tempdir().unwrap();
    let (hub, seen) = (Hub::new(), Noted::default());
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
    let mut longest = Duration::ZERO;
    for i in 0..10 {
        let began = Instant::now();
        // A longer body each time, so the size alone tells every look that it changed.
        write(&file, &format!("package main {}", "/".repeat(i + 1)));
        tokio::time::sleep(SETTLE / 4).await;
        longest = longest.max(began.elapsed());
    }
    let early = count(&seen);
    a_while().await;
    // Edits that a busy machine made further apart than a change takes to settle are changes of their own.
    if longest < SETTLE / 2 {
        assert_eq!((early, count(&seen)), (0, 1), "{longest:?}");
    }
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
    let (hub, seen) = (Hub::new(), Noted::default());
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
    let b = Noted::default();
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
    let late = Noted::default();
    let hub = Hub::that_asks(false);
    // Drive the looks by hand: no task of the hub's own.
    hub.lock().running = true;
    let looked = || look(&hub.wanted().unwrap(), None, &hub.stir).0;
    let _a = hub.watch(sets, noting(&first));
    let in_flight = looked();
    let _b = hub.watch(set(other.path(), &["*.go"]), noting(&late));
    assert_eq!(
        hub.take(&in_flight, Seen::OnTimer),
        (INTERVAL, false),
        "the newcomer is looked at again in an interval"
    );
    for _ in 0..3 {
        hub.take(&looked(), Seen::OnTimer);
    }
    assert_eq!((count(&first), count(&late)), (0, 0));
}

/// What is saved between the start of the watching and the first look, which a busy machine makes late, is a change.
#[tokio::test]
async fn a_save_before_the_first_look_is_a_change() {
    let (_t, file, seen, sets) = watched();
    let hub = Hub::that_asks(false);
    hub.lock().running = true;
    let looked = || look(&hub.wanted().unwrap(), None, &hub.stir).0;
    // Longer than a file's time is late by.
    let tick = Duration::from_millis(30);
    std::thread::sleep(tick);
    let _a = hub.watch(sets, noting(&seen));
    std::thread::sleep(tick);
    write(&file, "package main // saved");
    assert!(hub.take(&looked(), Seen::OnTimer).1);
    hub.take(&looked(), Seen::OnTimer);
    assert_eq!(count(&seen), 1);
}

/// What came and went until then beside the files that matter is none, though the folder changed.
#[tokio::test]
async fn what_no_glob_matches_is_no_change_before_the_first_look() {
    let (_t, file, seen, sets) = watched();
    let hub = Hub::that_asks(false);
    hub.lock().running = true;
    let looked = || look(&hub.wanted().unwrap(), None, &hub.stir).0;
    let tick = Duration::from_millis(30);
    std::thread::sleep(tick);
    let _a = hub.watch(sets, noting(&seen));
    std::thread::sleep(tick);
    let other = file.with_extension("tmp");
    for _ in 0..3 {
        write(&other, "");
        std::fs::remove_file(&other).unwrap();
        hub.take(&looked(), Seen::OnTimer);
    }
    assert_eq!(count(&seen), 0);
}

/// A file that came or went is told apart from one that changed, with the folder above it that stays; one that is replaced is
/// there as before.
#[tokio::test]
async fn what_came_or_went_is_told_with_where() {
    let (t, file, _, _) = watched();
    let seen: Arc<Mutex<Vec<crate::watch::One>>> = Arc::default();
    let hub = Hub::that_asks(false);
    hub.lock().running = true;
    let all = seen.clone();
    let sets = set(t.path(), &["**/*.go"]);
    let _a = hub.watch(sets, Box::new(move |of| lock(&all).extend(of)));
    let look = || {
        hub.take(
            &look(&hub.wanted().unwrap(), None, &hub.stir).0,
            Seen::OnTimer,
        )
    };
    let told = || {
        look();
        look();
        let all = std::mem::take(&mut *lock(&seen));
        all.into_iter()
            .map(|one| (one.path, one.place))
            .collect::<Vec<_>>()
    };
    told();
    let (top, new) = (t.path().to_path_buf(), t.path().join("run-7/deep/out.go"));
    write(&new, "");
    assert_eq!(told(), [(new.clone(), Some(top.clone()))]);
    write(&new, "more");
    assert_eq!(told(), [(new.clone(), None)], "it was there");
    std::fs::remove_dir_all(t.path().join("run-7")).unwrap();
    assert_eq!(told(), [(new, Some(top))]);
    std::fs::remove_file(&file).unwrap();
    look();
    write(&file, "package other");
    assert_eq!(told(), [(file, None)]);
}

/// A pattern that begins with `!` leaves out the files that it matches, and a folder with all that is in it, for the watcher
/// that has it.
#[tokio::test]
async fn what_a_pattern_leaves_out_is_no_change() {
    let (_t, file, _, _) = watched();
    let dir = file.parent().unwrap();
    let (all, some) = (Noted::default(), Noted::default());
    let hub = Hub::that_asks(false);
    hub.lock().running = true;
    let _a = hub.watch(set(dir, &["**/*"]), noting(&all));
    let but = set(dir, &["**/*", "!**/app.log", "!gen/", "!./a/*.ts"]);
    let _s = hub.watch(but.clone(), noting(&some));
    let looked = || look(&hub.wanted().unwrap(), None, &hub.stir).0;
    hub.take(&looked(), Seen::OnTimer);
    for (at, left_out) in [
        ("app.log", true),
        ("a/app.log", true),
        ("gen/deep/x.go", true),
        ("a/b.ts", true),
        ("a/b/c.ts", false),
        ("generated.go", false),
    ] {
        write(&dir.join(at), "1");
        for _ in 0..2 {
            hub.take(&looked(), Seen::OnTimer);
        }
        assert_eq!(std::mem::take(&mut *lock(&all)), [dir.join(at)]);
        assert_eq!(
            std::mem::take(&mut *lock(&some)).is_empty(),
            left_out,
            "{at}"
        );
        assert_eq!(but[0].has(&dir.join(at)), !left_out, "{at}");
    }
}

/// The same of a file that is moved there and keeps an old time. Windows keeps both times of it.
#[cfg(unix)]
#[tokio::test]
async fn a_file_moved_there_before_the_first_look_is_a_change() {
    let (_t, file, seen, sets) = watched();
    let from = file.with_extension("moved");
    write(&from, "package main // moved");
    let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    let old = std::fs::File::options().write(true).open(&from).unwrap();
    old.set_modified(hour_ago).unwrap();
    let hub = Hub::that_asks(false);
    hub.lock().running = true;
    let looked = || look(&hub.wanted().unwrap(), None, &hub.stir).0;
    let tick = Duration::from_millis(30);
    std::thread::sleep(tick);
    let _a = hub.watch(sets, noting(&seen));
    std::thread::sleep(tick);
    std::fs::rename(from, &file).unwrap();
    assert!(hub.take(&looked(), Seen::OnTimer).1);
    hub.take(&looked(), Seen::OnTimer);
    assert_eq!(*lock(&seen), [file], "and not its folder");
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
    hub.take(&looked(), Seen::Stirred(Instant::now()));
    write(&file, "pack");
    assert!(
        hub.take(&looked(), Seen::Stirred(Instant::now())).1,
        "it is settling"
    );
    assert_eq!(count(&seen), 0);
    write(&file, "package main // saved");
    assert!(
        hub.take(&looked(), Seen::Quiet).1,
        "told late: just written"
    );
    tokio::time::sleep(SETTLE).await;
    assert!(!hub.take(&looked(), Seen::Quiet).1);
    assert_eq!(count(&seen), 1);
}

/// Whatever is written all the time, a save elsewhere is reported, and so is one among the same files: at once where only
/// folders come and go beside it, and after [`LONGEST`] where the files of the same watcher never settle.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_that_never_settle_hold_no_other_back() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().to_path_buf();
    write(&dir.join("src/a.ts"), "1");
    write(&dir.join("logs/app.log"), "");
    let (hub, quiet, same, noisy) = (
        Hub::new(),
        Noted::default(),
        Noted::default(),
        Noted::default(),
    );
    let _q = hub.watch(set(&dir, &["src/*.ts"]), noting(&quiet));
    let _s = hub.watch(set(&dir, &["src/**/*.ts"]), noting(&same));
    let _n = hub.watch(set(&dir, &["**/*"]), noting(&noisy));
    a_while().await;
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (at, ends) = (dir.clone(), stop.clone());
    let writer = std::thread::spawn(move || {
        use std::io::Write;
        while !ends.load(std::sync::atomic::Ordering::Relaxed) {
            let log = std::fs::File::options()
                .append(true)
                .open(at.join("logs/app.log"));
            log.unwrap().write_all(b"a line\n").unwrap();
            let _ = std::fs::create_dir(at.join("src/tmp"));
            std::thread::sleep(Duration::from_millis(30));
            let _ = std::fs::remove_dir(at.join("src/tmp"));
        }
    });
    tokio::time::sleep(SETTLE * 5).await;
    assert_eq!((count(&quiet), count(&same)), (0, 0));
    let saved = Instant::now();
    write(&dir.join("src/a.ts"), "22");
    let all = || [&quiet, &same, &noisy].iter().all(|s| count(s) > 0);
    let mut took = None;
    while !all() && saved.elapsed() < LONGEST * 3 {
        tokio::time::sleep(SETTLE / 4).await;
        if took.is_none() && count(&quiet) > 0 && count(&same) > 0 {
            took = Some(saved.elapsed());
        }
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    writer.join().unwrap();
    let limit = if TOLD { SETTLE * 20 } else { LONGEST };
    assert!(took.is_some_and(|t| t < limit), "{took:?}");
    assert!(all(), "the one whose own files never settle");
    assert!(saved.elapsed() < LONGEST * 2, "{:?}", saved.elapsed());
}

/// A folder that is made in another spelling than the glob's is the same one where the disk takes it so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_that_comes_later_in_another_spelling_is_watched() {
    for (glob, made) in [("later/*.ts", "Later"), ("caf\u{e9}/*.ts", "cafe\u{301}")] {
        let t = tempfile::tempdir().unwrap();
        let (hub, seen) = (Hub::new(), Noted::default());
        let _watching = hub.watch(set(t.path(), &[glob]), noting(&seen));
        a_while().await;
        std::fs::create_dir(t.path().join(made)).unwrap();
        // The disk decides: a case-sensitive one has two folders here.
        let same = t.path().join(glob.trim_end_matches("/*.ts")).exists();
        a_while().await;
        write(&t.path().join(made).join("a.ts"), "1");
        a_while().await;
        assert_eq!(count(&seen), usize::from(same), "{glob}");
        write(&t.path().join(made).join("a.ts"), "22");
        a_while().await;
        assert_eq!(count(&seen), 2 * usize::from(same), "{glob}");
    }
}
