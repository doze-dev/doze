//! A save of an `env_file` restarts the app or service that runs with it, without `watch`: when a variable changed, and
//! only one that runs.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

mod common;

use common::*;
use doze_engine::events::Kind;
use doze_engine::{Cause, Engine, ProcessSpec, State, Step};
use std::time::Duration;

const LONG: Duration = Duration::from_secs(20);

/// Longer than a save takes to be noticed.
async fn a_while() {
    tokio::time::sleep(Duration::from_millis(3000)).await;
}

/// `spec` with `app.env`, whose KEY it writes to the file `got` once it is ready.
fn with_file(d: &Dir, mut spec: ProcessSpec) -> ProcessSpec {
    let got = d.file("got").to_string_lossy().into_owned();
    spec.env_file = Some(d.file("app.env"));
    spec.on_ready = vec![Step::argv(run(&["envto", &got, "KEY"]))];
    spec
}

fn save(d: &Dir, text: &str) {
    std::fs::write(d.file("app.env"), text).unwrap();
}

fn got(d: &Dir) -> Vec<String> {
    let text = std::fs::read_to_string(d.file("got")).unwrap_or_default();
    text.lines().map(str::to_owned).collect()
}

fn up(e: &Engine) -> bool {
    e.get("api").is_some_and(|i| i.state.running())
}

/// Behind doze, holding its port itself, and without one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_saved_variable_restarts_what_runs_with_it() {
    for how in ["fronted", "direct", "portless"] {
        let d = Dir::new(&format!("envsaved{how}"));
        save(&d, "KEY=one\nPORT=9\nSTARTS=/nowhere\n");
        let mut spec = with_file(&d, listener(&d, 0));
        match how {
            "direct" => {
                spec.direct = true;
                let port = doze_engine::ports::free_port().unwrap();
                spec = spec.port(port).env("PORT", &port.to_string());
            }
            "portless" => {
                spec.port = None;
                spec = spec.env("PORT", "0");
            }
            _ => {}
        }
        let e = Engine::builder("t", d.path())
            .service(svc("api", spec))
            .build()
            .unwrap();
        let mut rx = e.events();
        e.wake("api", Cause::Command).await.unwrap();
        let first = pid_of(&e, "api");
        // Nothing it runs with: a comment, the same again, and variables that the block or doze sets over the file.
        tokio::time::sleep(Duration::from_millis(1200)).await;
        save(&d, "# said\nexport KEY='one'\nPORT=10\nSTARTS=/elsewhere\n");
        a_while().await;
        assert_eq!(pid_of(&e, "api"), first, "{how}: no variable changed");
        save(&d, "KEY=two\n");
        assert!(eventually(LONG, || got(&d).len() == 2 && up(&e)).await);
        assert_eq!(got(&d), ["one", "two"], "{how}");
        let path = d.file("app.env").to_string_lossy().into_owned();
        let mut causes = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev.kind, Kind::Sleep | Kind::Wake) {
                causes.push((ev.kind, ev.cause));
            }
        }
        assert_eq!(
            causes,
            [
                (Kind::Wake, Cause::Command),
                (Kind::Sleep, Cause::Watch(path.clone())),
                (Kind::Wake, Cause::Watch(path))
            ]
        );
        // Gone for a moment, as some editors leave it: nothing is known to have changed.
        let second = pid_of(&e, "api");
        std::fs::remove_file(d.file("app.env")).unwrap();
        a_while().await;
        assert_eq!(pid_of(&e, "api"), second, "{how}: the file is gone");
        e.shutdown().await;
    }
}

/// Asleep, off or stopped, it stays so and has the new value when it wakes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_saved_variable_wakes_nothing() {
    let d = Dir::new("envasleep");
    save(&d, "KEY=one\n");
    let e = Engine::builder("t", d.path())
        .service(svc("api", with_file(&d, listener(&d, 0))))
        .build()
        .unwrap();
    for how in ["idle", "stop", "off"] {
        e.wake("api", Cause::Command).await.unwrap();
        tokio::time::sleep(Duration::from_millis(1200)).await;
        match how {
            "idle" => e.stop("api", Cause::Idle).await.unwrap(),
            "stop" => e.stop("api", Cause::Command).await.unwrap(),
            _ => e.set_off("api", true).await.unwrap(),
        }
        save(&d, &format!("KEY={how}\n"));
        a_while().await;
        assert_eq!(e.get("api").unwrap().state, State::Reaped, "{how}");
    }
    e.set_off("api", false).await.unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    assert_eq!(got(&d), ["one", "idle", "stop", "off"]);
    e.shutdown().await;
}

/// What is saved after the program was given its variables, and before it is ready, is not lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_during_the_start_counts() {
    let d = Dir::new("envstarting");
    save(&d, "KEY=one\n");
    let e = Engine::builder("t", d.path())
        .service(svc("api", with_file(&d, listener(&d, 1500))))
        .build()
        .unwrap();
    let woken = e.clone();
    let woken = tokio::spawn(async move { woken.wake("api", Cause::Command).await });
    assert!(eventually(LONG, || lines(&d.file("starts")) == 1).await);
    save(&d, "KEY=two\n");
    woken.await.unwrap().unwrap();
    assert!(eventually(LONG, || lines(&d.file("starts")) == 2 && up(&e)).await);
    assert!(eventually(LONG, || got(&d).len() == 2).await);
    a_while().await;
    assert_eq!(lines(&d.file("starts")), 2, "and only once");
    e.shutdown().await;
}

/// The next save starts one that failed for want of a variable: its file was not there, or was no text.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_one_is_started_by_the_save_that_mends_it() {
    is_mended("envmended", None).await;
    is_mended("envnotext", Some(b"KEY=\xff\n")).await;
}

async fn is_mended(tag: &str, broken: Option<&[u8]>) {
    let d = Dir::new(tag);
    if let Some(broken) = broken {
        std::fs::write(d.file("app.env"), broken).unwrap();
    }
    let e = Engine::builder("t", d.path())
        .service(svc("api", with_file(&d, listener(&d, 0))))
        .build()
        .unwrap();
    let why = e.wake("api", Cause::Command).await.unwrap_err().to_string();
    assert_eq!(why.contains("is not UTF-8 text"), broken.is_some(), "{why}");
    tokio::time::sleep(Duration::from_millis(1200)).await;
    save(&d, "KEY=there\n");
    assert!(eventually(LONG, || up(&e) && got(&d) == ["there"]).await);
    e.shutdown().await;
}

/// A program that writes another value into its own file at each start is followed three times, and then said. Once the file
/// is left alone it is started once more. How it ends is `env_file_tests.rs`'s, where no time has to pass.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_writes_its_own_file_is_not_restarted_for_ever() {
    let d = Dir::new("envown");
    save(&d, "KEY=one\n");
    let mut spec = with_file(&d, listener(&d, 0));
    let file = d.file("app.env").to_string_lossy().into_owned();
    spec.on_ready = vec![Step::argv([
        "sh",
        "-c",
        "echo KEY=secret$$ > \"$0\"",
        &file,
    ])];
    let e = Engine::builder("t", d.path())
        .service(svc("api", spec))
        .build()
        .unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    let said = || e.get("api").unwrap().conditions;
    assert!(eventually(LONG, || !said().is_empty()).await);
    let said = said();
    assert!(
        said[0].title.starts_with("runs with older variables"),
        "{said:?}"
    );
    assert!(said[0].detail.ends_with("app.env: KEY"), "{said:?}");
    assert!(!format!("{said:?}").contains("secret"), "{said:?}");
    a_while().await;
    assert_eq!(lines(&d.file("starts")), 4);
    assert!(up(&e), "it runs on");
    assert!(eventually(LONG, || lines(&d.file("starts")) == 5 && up(&e)).await);
    a_while().await;
    a_while().await;
    assert_eq!(lines(&d.file("starts")), 5);
    e.shutdown().await;
}

/// [`with_file`], of a program that first runs `script` in a shell, where `$0` is the file `said`, and goes on when that does.
#[cfg(unix)]
fn after(d: &Dir, script: &str, said: &str) -> ProcessSpec {
    let mut spec = with_file(d, listener(d, 0));
    let said = d.file(said).to_string_lossy().into_owned();
    let script = format!("{script}; exec \"$@\"");
    let shell = ["sh", "-c", &script, &said].map(str::to_owned);
    spec.run.splice(0..0, shell);
    spec
}

/// While it does not run, each save is tried at once, however many were wrong.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_save_of_one_that_does_not_run_is_tried() {
    let d = Dir::new("envwrong");
    save(&d, "KEY=wrong0\n");
    let wrong = "echo $KEY >> \"$0\"; test $KEY = right || exit 1";
    let spec = after(&d, wrong, "tried");
    let e = Engine::builder("t", d.path())
        .service(svc("api", spec))
        .build()
        .unwrap();
    e.wake("api", Cause::Command).await.unwrap_err();
    let is_tried = |value: &str| {
        let text = std::fs::read_to_string(d.file("tried")).unwrap_or_default();
        text.lines().any(|l| l == value)
    };
    for n in 1..=7 {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        save(&d, &format!("KEY=wrong{n}\n"));
        let soon = Duration::from_secs(6);
        assert!(
            eventually(soon, || is_tried(&format!("wrong{n}"))).await,
            "{n}"
        );
    }
    save(&d, "KEY=right\n");
    assert!(eventually(LONG, || is_tried("right") && up(&e)).await);
    e.shutdown().await;
}

/// One that writes its file and then fails is not started again for that for ever, and why it failed says so. A person's
/// save is still tried at once.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_writes_its_own_file_and_fails_is_left_too() {
    let d = Dir::new("envownfails");
    save(&d, "KEY=one\n");
    let writes =
        "echo $KEY >> \"$0.tried\"; test $KEY = right || { echo KEY=secret$$ > \"$0\"; exit 1; }";
    let spec = after(&d, writes, "app.env");
    let tried = d.file("app.env.tried");
    let e = Engine::builder("t", d.path())
        .service(svc("api", spec))
        .build()
        .unwrap();
    e.wake("api", Cause::Command).await.unwrap_err();
    let why = || e.get("api").unwrap().last_error;
    let said = "its env_file changed during its last starts; the next try is once that is left alone for 10s";
    assert!(eventually(LONG, || why().contains(said)).await, "{}", why());
    assert!(!why().contains("secret"), "{}", why());
    assert_eq!(lines(&tried), 4);
    // What the program had, put back: there is nothing to try, and nothing is said of the file any more.
    let had = std::fs::read_to_string(&tried).unwrap();
    save(&d, &format!("KEY={}\n", had.lines().last().unwrap()));
    let quiet = || !why().contains("its env_file");
    assert!(eventually(LONG, quiet).await, "{}", why());
    a_while().await;
    assert!(quiet() && lines(&tried) == 4, "{}", why());
    save(&d, "KEY=right\n");
    let soon = Duration::from_secs(8);
    assert!(eventually(soon, || up(&e)).await, "{}", why());
    assert_eq!(lines(&tried), 5);
    e.shutdown().await;
}

/// A person who saves one value after the other: the last one is what runs in the end, and nothing is said any more. So it
/// is when they put back what the program has.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_last_of_many_saves_is_applied_once() {
    let d = Dir::new("envmany");
    save(&d, "KEY=0\n");
    let e = Engine::builder("t", d.path())
        .service(svc("api", with_file(&d, listener(&d, 0))))
        .build()
        .unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    let behind = || !e.get("api").unwrap().conditions.is_empty();
    for n in 1..=5 {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        save(&d, &format!("KEY={n}\n"));
        if n < 4 {
            assert!(eventually(LONG, || got(&d).len() == n + 1 && up(&e)).await);
        } else {
            assert!(eventually(LONG, behind).await, "{n} waits");
        }
    }
    save(&d, "KEY=3\n");
    assert!(eventually(LONG, || !behind()).await, "it has that one");
    save(&d, "KEY=5\n");
    assert!(eventually(LONG, || got(&d).len() == 5 && up(&e)).await);
    assert_eq!(got(&d), ["0", "1", "2", "3", "5"]);
    assert!(eventually(LONG, || !behind()).await);
    a_while().await;
    assert_eq!(lines(&d.file("starts")), 5);
    e.shutdown().await;
}

/// A password manager's: it is read when the program starts, and by nobody else.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pipe_is_read_by_the_start_alone() {
    let d = Dir::new("envpipe");
    let pipe = d.file("app.env");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = reads.clone();
    // Each write waits for a reader. The thread ends with the test's process.
    std::thread::spawn(move || {
        while std::fs::write(&pipe, "KEY=one\n").is_ok() {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let e = Engine::builder("t", d.path())
        .service(svc("api", with_file(&d, listener(&d, 0))))
        .build()
        .unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    let now = || reads.load(std::sync::atomic::Ordering::SeqCst);
    let at_the_start = now();
    a_while().await;
    a_while().await;
    assert_eq!(now(), at_the_start, "nobody read it since");
    assert_eq!(got(&d), ["one"]);
    e.shutdown().await;
}

/// One that watches `src/*.ts` too and takes `delay` seconds to start, started. Its file `saw` gets a line at each start:
/// the variable and the code that it was started with.
#[cfg(unix)]
async fn with_code(d: &Dir, delay: &str) -> Engine {
    std::fs::create_dir_all(d.file("src")).unwrap();
    code(d, "0");
    save(d, "KEY=0\n");
    let script = format!("echo $KEY $(cat src/a.ts) >> \"$0\"; sleep {delay}");
    let e = Engine::builder("t", d.path())
        .service(svc("api", after(d, &script, "saw")).watch(d.path(), &["src/*.ts"]))
        .build()
        .unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    e
}

#[cfg(unix)]
fn code(d: &Dir, text: &str) {
    std::fs::write(d.file("src").join("a.ts"), text).unwrap();
}

/// How often it was started, and with what the last time.
#[cfg(unix)]
fn saw(d: &Dir) -> (usize, String) {
    let text = std::fs::read_to_string(d.file("saw")).unwrap_or_default();
    let last = text.lines().last().unwrap_or_default().to_owned();
    (text.lines().count(), last)
}

/// A branch switch that changes the code and the variables is one restart, however often it is done; and whatever the pause
/// between the save of one and of the other, both are what runs in the end.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn code_and_variables_that_change_together_both_run() {
    let d = Dir::new("envcode");
    let e = with_code(&d, "0.4").await;
    for n in 1..=5 {
        let before = saw(&d).0;
        save(&d, &format!("KEY={n}\n"));
        code(&d, &n.to_string());
        let want = format!("{n} {n}");
        assert!(eventually(LONG, || saw(&d).1 == want && up(&e)).await);
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert_eq!(saw(&d), (before + 1, want), "once");
    }
    let mut n = 10;
    for env_first in [true, false] {
        for gap in [100, 300, 500, 800, 1200] {
            n += 1;
            for env in [env_first, !env_first] {
                if env {
                    save(&d, &format!("KEY={n}\n"));
                } else {
                    code(&d, &n.to_string());
                }
                tokio::time::sleep(Duration::from_millis(gap)).await;
            }
            let runs = || saw(&d).1 == format!("{n} {n}") && up(&e);
            // So many restarts in a row get the pause of five seconds, and a look on a timer comes up to two later.
            let soon = Duration::from_secs(10);
            assert!(eventually(soon, runs).await, "{gap}: {:?}", saw(&d));
        }
    }
    assert!(e.get("api").unwrap().conditions.is_empty());
    e.shutdown().await;
}

/// The system tells of a save of the file: it is followed sooner than a look on a timer would come upon it, and settle.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_saved_variable_is_noticed_at_once() {
    let d = Dir::new("envsoon");
    save(&d, "KEY=0\n");
    let e = Engine::builder("t", d.path())
        .service(svc("api", with_file(&d, listener(&d, 0))))
        .build()
        .unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let first = pid_of(&e, "api");
    save(&d, "KEY=1\n");
    let gone = || pid_of(&e, "api") != first;
    assert!(eventually(Duration::from_millis(900), gone).await);
    e.shutdown().await;
}
