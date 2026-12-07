//! The live view against a real engine: runs made by hand, never by the gates or CI (they need a running
//! `doze-containersd` under a throwaway home; nothing here starts or stops one).
use super::{Top, frame, until};
use std::time::{Duration, Instant};

/// The live view against a real engine: `DOZE_TOP_REAL_HOME=<home of a running doze-containersd>
/// DOZE_TOP_FRAMES=<file> cargo test -p doze-cli --test containers_top real -- --ignored`. It opens the view,
/// keeps each screen as it stood, presses `w` (the person choosing to wake; without the engine's kernel that
/// fails, honestly), reads the engine's log and the engine screen, and leaves. `DOZE_TOP_REAL_KEYS` replaces the
/// keys pressed after the first screen: each word is typed, then for a second (four after `w`)
/// every screen that stands is kept; a word `WAIT<n>` presses nothing for n seconds.
#[test]
#[ignore = "needs a running engine: see the comment"]
fn real_engine_by_hand() {
    let home = std::path::PathBuf::from(std::env::var("DOZE_TOP_REAL_HOME").unwrap());
    let mut top = Top::at(&home, &home, None);
    until("the stored state is drawn", || {
        top.has("\x1b[?1049h") && top.shows("q quit")
    });
    std::thread::sleep(Duration::from_secs(1));
    frame(&top, "opened");
    let keys = std::env::var("DOZE_TOP_REAL_KEYS")
        .unwrap_or_else(|_| "w L ESC :engineRET :diskRET :imagesRET :volumesRET ? ESC".into());
    for word in keys.split_whitespace() {
        // `WAIT<n>`: n seconds with no key (to watch the engine go to sleep on its own).
        let (typed, secs) = match word.strip_prefix("WAIT") {
            Some(secs) => (String::new(), secs.parse().unwrap()),
            None => (
                word.replace("ESC", "\x1b")
                    .replace("RET", "\r")
                    .replace("DEL", "\x7f"),
                if word == "w" { 4 } else { 1 },
            ),
        };
        let pressed = Instant::now();
        top.press(typed.as_bytes());
        // Every screen that stood while it waited, so a wake is kept frame by frame.
        let mut last = String::new();
        while pressed.elapsed() < Duration::from_secs(secs) {
            let now = top.sees();
            if now != last {
                frame(
                    &top,
                    &format!("{word} +{} ms", pressed.elapsed().as_millis()),
                );
                last = now;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    top.press(b"\x1b\x1bq");
    let (code, _) = top.ended();
    assert_eq!(code, Some(0));
}

/// A process's resident memory in KiB and its CPU time in hundredths of a second, as `ps` says them.
fn sample(pid: u32) -> (u64, u64) {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=,time=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut words = text.split_whitespace();
    let rss = words.next().unwrap().parse().unwrap();
    // `0:00.03`: minutes, seconds, hundredths.
    let time = words.next().unwrap();
    let (minutes, seconds) = time.split_once(':').unwrap();
    let hundredths = seconds.replace('.', "").parse::<u64>().unwrap();
    (rss, minutes.parse::<u64>().unwrap() * 6000 + hundredths)
}

/// The live view's weight at run time, by hand: `DOZE_TOP_REAL_HOME=<home> DOZE_TOP_BIN=<a release doze> cargo
/// test -p doze-cli --test containers_top weight -- --ignored --nocapture`. It prints how long the first frame
/// took from the program's start (beside the same program's `version`, which is what starting it costs), then
/// its resident memory and the CPU it used while it stood idle for a minute, and leaves with `q`.
#[test]
#[ignore = "needs a running engine: see the comment"]
fn weight_by_hand() {
    let home = std::path::PathBuf::from(std::env::var("DOZE_TOP_REAL_HOME").unwrap());
    let bin = std::env::var("DOZE_TOP_BIN").unwrap();
    let started = Instant::now();
    let version = std::process::Command::new(&bin)
        .arg("version")
        .output()
        .unwrap();
    let starting = started.elapsed();
    assert!(version.status.success());
    let started = Instant::now();
    let mut top = Top::at(&home, &home, None);
    while !top.shows("q quit") {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "no first frame"
        );
        std::thread::sleep(Duration::from_micros(200));
    }
    let first = started.elapsed();
    std::thread::sleep(Duration::from_secs(5));
    frame(&top, "idle");
    let pid = top.child.id();
    let (rss, before) = sample(pid);
    std::thread::sleep(Duration::from_secs(60));
    let (rss_after, after) = sample(pid);
    println!(
        "first frame {first:?} after start (starting the program alone: {starting:?}); idle resident {rss} KiB, \
         {rss_after} KiB a minute later; idle CPU {} ms in 60 s",
        (after - before) * 10
    );
    top.press(b"q");
    let (code, _) = top.ended();
    assert_eq!(code, Some(0));
}
