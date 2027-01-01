//! Saves that come while an app is being restarted for the one before, and apps that write what they watch themselves.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

mod common;

use common::*;
use doze_engine::{Cause, Engine};
use std::path::Path;
use std::time::Duration;

/// An app that watches `globs` in `src`, takes `delay` ms to start and notes what `src/a.ts` had in it when it did;
/// `env` is added.
async fn app(d: &Dir, delay: u64, globs: &[&str], env: &[(&str, String)]) -> Engine {
    let src = d.file("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.ts"), "0").unwrap();
    let mut spec = listener(d, delay)
        .env("LOADS", &src.join("a.ts").to_string_lossy())
        .env("LOADED", &d.file("loaded").to_string_lossy());
    for (name, value) in env {
        spec = spec.env(name, value);
    }
    let e = Engine::builder("t", d.path())
        .service(svc("api", spec).watch(&src, globs))
        .build()
        .unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    e
}

/// Long enough for a save to be noticed, where files are looked at on a timer too.
const NOTICED: Duration = Duration::from_millis(if cfg!(windows) { 8000 } else { 1500 });

fn loaded(d: &Dir) -> String {
    std::fs::read_to_string(d.file("loaded")).unwrap_or_default()
}

fn starts(d: &Dir) -> usize {
    lines(&d.file("starts"))
}

fn save(d: &Dir, text: &str) {
    std::fs::write(d.file("src").join("a.ts"), text).unwrap();
}

/// Waits until the code last saved runs and nothing is started any more.
async fn settled(d: &Dir, e: &Engine, text: &str) -> bool {
    let runs = || loaded(d) == text && e.get("api").is_some_and(|i| i.state.running());
    // A save during a start starts it once more, also when the program came to read it already.
    for _ in 0..2 {
        let ran = eventually(Duration::from_secs(20), runs).await;
        let n = starts(d);
        tokio::time::sleep(NOTICED).await;
        if ran && starts(d) == n && loaded(d) == text {
            return true;
        }
    }
    false
}

/// Two saves, however far apart: the code that then runs is the last one saved, and it was started for each save once at
/// most.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_last_of_two_saves_runs_whatever_the_pause_between_them() {
    let d = Dir::new("watchgaps");
    let e = app(&d, 700, &["*.ts"], &[]).await;
    tokio::time::sleep(NOTICED).await;
    let gaps = [
        0, 50, 110, 150, 200, 300, 500, 700, 800, 850, 900, 1000, 1300, 1600, 2000,
    ];
    for (round, gap) in gaps.into_iter().enumerate() {
        // Windows does not say that the app wrote nothing, and then saves at one moment of every start pass for its own.
        if cfg!(windows) && round % 2 == 1 {
            tokio::time::sleep(Duration::from_millis(900)).await;
        }
        let before = starts(&d);
        save(&d, &format!("first {gap}"));
        tokio::time::sleep(Duration::from_millis(gap)).await;
        let last = format!("the last after {gap}");
        save(&d, &last);
        assert!(
            settled(&d, &e, &last).await,
            "{gap} ms apart, runs {:?}",
            loaded(&d)
        );
        let n = starts(&d) - before;
        assert!((1..=2).contains(&n), "{gap} ms apart: {n} starts");
    }
    e.shutdown().await;
}

/// Saves that come right after each start, as evenly as a program's: the app writes nothing then, so each is followed.
#[cfg(not(windows))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn even_saves_are_followed_while_the_app_writes_nothing() {
    let d = Dir::new("watcheven");
    let e = app(&d, 0, &["*.ts"], &[]).await;
    tokio::time::sleep(NOTICED).await;
    for i in 0..10 {
        let text = format!("save {i}");
        save(&d, &text);
        let runs = || loaded(&d) == text && e.get("api").is_some_and(|i| i.state.running());
        assert!(eventually(Duration::from_secs(5), runs).await, "{text}");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert_eq!(condition(&e), None);
    e.shutdown().await;
}

fn condition(e: &Engine) -> Option<String> {
    let found = e.get("api")?.conditions.into_iter();
    found
        .filter(|c| c.id == "behind_own_files")
        .map(|c| c.title)
        .next()
}

fn own(d: &Dir) -> String {
    d.file("src").join("app.log").to_string_lossy().into_owned()
}

/// Waits until it says that it is not restarted any more for that, and then for a while. How often it was started.
async fn held(d: &Dir, e: &Engine) -> usize {
    let for_good = |t: &str| t.contains("changes after each") || t.contains("left alone");
    let said = || condition(e).is_some_and(|t| t.contains("app.log") && for_good(&t));
    assert!(
        eventually(Duration::from_secs(60), said).await,
        "{:?}",
        condition(e)
    );
    let n = starts(d);
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(starts(d), n, "started again though it is held");
    n
}

/// An app that writes a log it watches, when it starts or all the time, is not restarted for ever and says why; a save of
/// its code still restarts it at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_app_that_writes_what_it_watches_is_held_and_its_code_is_followed() {
    // Where files are looked at once a second, one that changes as often is never at rest, and restarts nothing.
    let often = if cfg!(windows) { "2500" } else { "1000" };
    for every in [None, Some(often)] {
        let d = Dir::new(&format!("watchown{}", every.is_some()));
        let mut env = vec![("WRITES", own(&d))];
        env.extend(every.map(|n| ("WRITES_EVERY", n.to_owned())));
        let e = app(&d, 0, &["**/*"], &env).await;
        let n = held(&d, &e).await;
        // Six, and more only where a machine is too busy for even times.
        assert!((6..=12).contains(&n), "{every:?}: {n} starts");
        save(&d, "saved");
        let runs = eventually(NOTICED * 4, || loaded(&d) == "saved").await;
        assert!(runs, "{every:?}");
        assert!(held(&d, &e).await <= n + 6, "{every:?}");
        assert!(Path::new(&own(&d)).exists());
        e.shutdown().await;
    }
}

/// What it keeps open for writing, and what it makes beside that, is its own from the first change on: no restart, and only
/// `doze why` has it. Its code is followed.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_an_app_keeps_open_for_writing_restarts_nothing() {
    let d = Dir::new("watchopen");
    let env = [
        ("WRITES", own(&d)),
        ("WRITES_EVERY", "400".to_owned()),
        ("WRITES_OPEN", "1".to_owned()),
    ];
    let e = app(&d, 0, &["**/*"], &env).await;
    for text in ["one", "two"] {
        let n = starts(&d);
        tokio::time::sleep(NOTICED * 2).await;
        assert_eq!((starts(&d), condition(&e)), (n, None));
        assert_eq!(e.open_files("api"), [std::path::PathBuf::from(own(&d))]);
        save(&d, text);
        assert!(eventually(NOTICED * 4, || loaded(&d) == text).await);
        assert_eq!(starts(&d), n + 1);
    }
    e.shutdown().await;
}
