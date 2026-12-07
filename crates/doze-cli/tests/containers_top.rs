//! `doze containers top`, the real binary on a pseudo-terminal against the scripted engine (the one protocol fake,
//! tests/support/engine.rs): it draws the stored state, looking and filtering send the engine nothing that wakes
//! it, `w` sends `engine.wake`, and `q` gives the terminal back. What each screen says is held by
//! doze-containers-tui's own snapshot tests; this holds the edge: the terminal, the threads and the wire.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/engine.rs"]
mod engine;
#[path = "support/fixture.rs"]
mod fixture;

use fixture::Sandbox;
use std::io::{Read as _, Write as _};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DOZE: &str = env!("CARGO_BIN_EXE_doze");

/// Waits until `seen` says so, at most 20 seconds.
fn until(what: &str, seen: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !seen() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn ops(engine: &engine::FixtureEngine) -> Vec<String> {
    engine
        .seen
        .lock()
        .unwrap()
        .iter()
        // What is not a request (the bytes typed into a shell's stream) is not an op.
        .filter_map(|l| {
            let v = serde_json::from_str::<serde_json::Value>(l).ok()?;
            Some(v.get("op")?.as_str()?.to_owned())
        })
        .collect()
}

/// `doze containers top` running on a pseudo-terminal of 100 by 14.
struct Top {
    child: std::process::Child,
    keys: std::fs::File,
    drawn: Arc<Mutex<Vec<u8>>>,
    reader: std::thread::JoinHandle<()>,
}

impl Top {
    fn open(sb: &Sandbox, run: &std::path::Path) -> Top {
        let pty = match doze_os::pty::open() {
            Ok(p) => p,
            Err(e) => panic!("no pseudo-terminal: {e}"),
        };
        // The terminal is given a size first (a new pseudo-terminal has none), then becomes doze.
        let mut cmd = Command::new("sh");
        cmd.args([
            "-c",
            "stty rows 14 cols 100 && exec \"$0\" containers top",
            DOZE,
        ])
        .current_dir(sb.project())
        .env("DOZE_HOME", sb.home())
        .env("DOZE_CONTAINERS_RUN", run)
        .env("DOZE_NO_UPDATE_NOTIFIER", "1")
        .env("TERM", "xterm-256color")
        .env_remove("NO_COLOR")
        .env_remove("CI")
        .stdin(pty.terminal.try_clone().unwrap())
        .stdout(pty.terminal.try_clone().unwrap())
        .stderr(pty.terminal.try_clone().unwrap());
        let child = cmd.spawn().unwrap();
        drop(cmd);
        drop(pty.terminal);
        let keys = pty.controller.try_clone().unwrap();
        let mut controller = pty.controller;
        let drawn = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&drawn);
        let reader = std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = controller.read(&mut buf) {
                if n == 0 {
                    break;
                }
                into.lock().unwrap().extend_from_slice(&buf[..n]);
            }
        });
        Top {
            child,
            keys,
            drawn,
            reader,
        }
    }

    /// Everything drawn so far, as the terminal received it.
    fn screen(&self) -> String {
        String::from_utf8_lossy(&self.drawn.lock().unwrap()).into_owned()
    }

    fn has(&self, word: &str) -> bool {
        self.screen().contains(word)
    }

    fn press(&mut self, keys: &[u8]) {
        self.keys.write_all(keys).unwrap();
    }

    /// Waits for it to end; its exit code and everything it drew.
    fn ended(mut self) -> (Option<i32>, String) {
        let status = self.child.wait().unwrap();
        self.reader.join().unwrap();
        let drawn = String::from_utf8_lossy(&self.drawn.lock().unwrap()).into_owned();
        (status.code(), drawn)
    }
}

/// `l` opens the sleeping container's kept log (`container.logs`, which wakes nothing); esc goes back.
fn read_the_log(top: &mut Top, engine: &engine::FixtureEngine) {
    top.press(b"l");
    until("l asks for the kept log", || {
        ops(engine).iter().any(|o| o == "container.logs") && top.has("logs")
    });
    let asked = engine
        .seen
        .lock()
        .unwrap()
        .iter()
        .find(|l| l.contains("container.logs"))
        .cloned()
        .unwrap();
    assert!(
        asked.contains("\"follow\":true") && asked.contains("\"tail\":2000"),
        "{asked}"
    );
    top.press(b"\x1b");
    std::thread::sleep(Duration::from_millis(300));
}

/// `s` on the sleeper hands the terminal to a shell: the view leaves its screen, the wait is named, the exec has a
/// terminal; when the engine closes the stream the view takes the screen back.
fn open_a_shell(top: &mut Top, engine: &engine::FixtureEngine) {
    let screens = |top: &Top, code: &str| top.screen().matches(code).count();
    top.press(b"s");
    until("s asks for an exec with a terminal", || {
        ops(engine).iter().any(|o| o == "container.exec")
    });
    let asked = engine
        .seen
        .lock()
        .unwrap()
        .iter()
        .find(|l| l.contains("container.exec"))
        .cloned()
        .unwrap();
    assert!(
        asked.contains("\"tty\":true") && asked.contains("\"argv\":[\"sh\"]"),
        "{asked}"
    );
    until("the wait and the way out are said outside the view", || {
        screens(top, "\x1b[?1049l") == 1
            && top.has("waking shop-db-1")
            && top.has("ctrl-d leaves the shell")
    });
    // The scripted engine closes a stream at the first bytes it is sent: the shell ends.
    std::thread::sleep(Duration::from_millis(300));
    top.press(b"exit\n");
    until("the view takes the screen back", || {
        screens(top, "\x1b[?1049h") == 2
    });
}

#[test]
fn top_draws_stored_state_wakes_only_on_w_and_gives_the_terminal_back() {
    let sb = Sandbox::new("top");
    let run = sb.root.join("run");
    let engine = engine::FixtureEngine::start(&run, "top");
    let mut top = Top::open(&sb, &run);
    until("the stored state is drawn", || {
        ["shop-db-1", "asleep", "build-tmp", "exited", "[64"]
            .iter()
            .all(|w| top.has(w))
    });
    assert!(top.has("\x1b[?1049h"), "it takes the alternate screen");
    until("both streams are open", || {
        let ops = ops(&engine);
        ops.iter().any(|o| o == "events") && ops.iter().any(|o| o == "stats")
    });
    // Moving, filtering and sorting are the view's own business.
    top.press(b"jk/db");
    until("the filter says how much it leaves", || top.has("clears"));
    // esc on its own (a terminal sends an escape and a key together for Alt), then a sort key.
    top.press(b"\x1b");
    std::thread::sleep(Duration::from_millis(300));
    top.press(b"3");
    std::thread::sleep(Duration::from_millis(300));
    read_the_log(&mut top, &engine);
    let reads = [
        "engine.status",
        "container.list",
        "disk.usage",
        "events",
        "stats",
        "container.logs",
    ];
    let asked = ops(&engine);
    assert!(
        asked.iter().all(|o| reads.contains(&o.as_str())),
        "looking sent the engine more than reads: {asked:?}"
    );
    // `w` is the person choosing to wake it.
    top.press(b"w");
    until("w asks for engine.wake", || {
        ops(&engine).iter().any(|o| o == "engine.wake")
    });
    open_a_shell(&mut top, &engine);
    top.press(b"q");
    let (code, drawn) = top.ended();
    // To look at it: DOZE_TOP_DUMP=<file> keeps the bytes the terminal received.
    if let Ok(path) = std::env::var("DOZE_TOP_DUMP") {
        std::fs::write(path, &drawn).unwrap();
    }
    assert_eq!(code, Some(0), "{drawn}");
    assert!(drawn.contains("\x1b[?1049l"), "it gives the screen back");
    assert_eq!(
        ops(&engine).iter().filter(|o| *o == "engine.wake").count(),
        1
    );
}

/// Without a terminal it refuses before it looks for an engine, and names what works in a pipe.
#[test]
fn top_in_a_pipe_refuses_and_names_status_w() {
    let sb = Sandbox::new("top-pipe");
    let out = Command::new(DOZE)
        .args(["containers", "top"])
        .current_dir(sb.project())
        .env("DOZE_HOME", sb.home())
        .env("DOZE_NO_UPDATE_NOTIFIER", "1")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "error[DZ0101]: the live view needs a terminal: it draws the whole screen and reads keys\n  fix: doze containers status -w   (the engine, redrawn as it changes; -o json for a program)\n"
    );
}
