//! `doze containers top`, the real binary on a pseudo-terminal against the scripted engine (the one protocol fake,
//! doze_containers_client::fake): it draws the stored state, looking and filtering send the engine nothing that wakes
//! it, `w` sends `engine.wake`, and `q` gives the terminal back. What each screen says is held by
//! doze-containers-tui's own snapshot tests; this holds the edge: the terminal, the threads and the wire.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/vt.rs"]
mod vt;

use doze_containers_client::fake::FakeEngine;
use doze_control::fixture::{FixtureDaemon, Script};
use doze_projects::StackKey;
use fixture::Sandbox;
use std::io::{Read as _, Write as _};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DOZE: &str = fixture::program::BUILT;

/// Waits until `seen` says so, at most 20 seconds.
fn until(what: &str, seen: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !seen() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn ops(engine: &FakeEngine) -> Vec<String> {
    engine
        .seen()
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
        Top::at(&sb.home(), &sb.project(), Some(run))
    }

    /// The live view for the engine of `home`; `run` moves its run directory (the scripted engine's).
    fn at(home: &std::path::Path, dir: &std::path::Path, run: Option<&std::path::Path>) -> Top {
        let pty = match doze_os::pty::open() {
            Ok(p) => p,
            Err(e) => panic!("no pseudo-terminal: {e}"),
        };
        // The terminal is given a size first (a new pseudo-terminal has none), then becomes doze.
        let mut cmd = Command::new("sh");
        cmd.args([
            "-c",
            "stty rows 14 cols 100 && exec \"$0\" containers top",
            // By hand, another build can be looked at (the weight run takes the release one).
            &std::env::var("DOZE_TOP_BIN").unwrap_or_else(|_| DOZE.to_owned()),
        ])
        .current_dir(dir)
        .envs(fixture::program::own(home))
        .env("DOZE_NO_UPDATE_NOTIFIER", "1")
        .env("TERM", "xterm-256color")
        .env_remove("NO_COLOR")
        .env_remove("CI")
        .stdin(pty.terminal.try_clone().unwrap())
        .stdout(pty.terminal.try_clone().unwrap())
        .stderr(pty.terminal.try_clone().unwrap());
        if let Some(run) = run {
            cmd.env("DOZE_CONTAINERS_RUN", run);
        }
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

    /// The screen as a person sees it now (the view redraws only the cells that changed).
    fn sees(&self) -> String {
        vt::screen(&self.drawn.lock().unwrap(), 100, 14)
    }

    /// Whether `words` stand on the screen now.
    fn shows(&self, words: &str) -> bool {
        self.sees().contains(words)
    }

    fn press(&mut self, keys: &[u8]) {
        self.keys.write_all(keys).unwrap();
    }

    /// Waits for it to end; its exit code and everything it drew.
    fn ended(mut self) -> (Option<i32>, String) {
        let status = self.child.wait().unwrap();
        // The terminal closes with the program; give the reader a moment to take in the last of it.
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.reader.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let drawn = String::from_utf8_lossy(&self.drawn.lock().unwrap()).into_owned();
        (status.code(), drawn)
    }
}

/// A test that fails must not leave the view running: it would stand on its terminal for ever.
impl Drop for Top {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `l` opens the sleeping container's kept log (`container.logs`, which wakes nothing); esc goes back.
fn read_the_log(top: &mut Top, engine: &FakeEngine) {
    top.press(b"l");
    until("l asks for the kept log", || {
        ops(engine).iter().any(|o| o == "container.logs") && top.has("logs")
    });
    let asked = engine
        .seen()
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

/// To look at the screens: DOZE_TOP_FRAMES=<file> gets each one appended as it stood, under its name.
fn frame(top: &Top, name: &str) {
    if let Ok(path) = std::env::var("DOZE_TOP_FRAMES") {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        writeln!(file, "=== {name}\n{}\n", top.sees()).unwrap();
    }
}

/// The other screens, each reached by its key and left by esc: details, images,
/// volumes, the disk with what a clean-up would remove, the engine. Every one is drawn from reads.
fn walk_the_screens(top: &mut Top, engine: &FakeEngine) {
    top.press(b"d");
    until("d opens the details", || {
        top.shows("localhost:5432 · no .doze name") && top.shows("7 times since created")
    });
    frame(top, "details");
    top.press(b"\x1b");
    std::thread::sleep(Duration::from_millis(300));
    for (go, shown) in [
        (&b":images\r"[..], "runs translated"),
        (b":volumes\r", "old_pgdata"),
        (
            b":disk\r",
            "Clean would remove 1 image, 1.2 GB. Volumes are kept.",
        ),
        (b":engine\r", "usually 0.4 s on this"),
    ] {
        top.press(go);
        until(shown, || top.shows(shown));
        frame(top, shown);
    }
    top.press(b":containers\r");
    std::thread::sleep(Duration::from_millis(300));
    // What the screens show was read once, on connecting; opening them reads nothing again (the engine's events
    // keep it). How much a volume holds changes without an event: the two screens that say it ask again.
    let asked = ops(engine);
    for (read, times) in [("image.list", 1), ("volume.list", 3), ("disk.reclaim", 1)] {
        assert_eq!(
            asked.iter().filter(|o| *o == read).count(),
            times,
            "{read}: {asked:?}"
        );
    }
    let dry = engine
        .seen()
        .iter()
        .all(|l| !l.contains("disk.reclaim") || l.contains("\"dry_run\":true"));
    assert!(dry, "looking at the disk only ever asks for a dry run");
}

/// It follows from where it read (the engine's view said 12 before the lists were read), the stock's events too:
/// nothing that happened between the lists and the stream is missed.
fn follows_from_where_it_read(engine: &FakeEngine) {
    let followed = engine
        .seen()
        .into_iter()
        .find(|l| l.contains(r#""op":"events""#))
        .unwrap();
    assert!(
        followed.contains(r#""since":12"#) && followed.contains(r#""stock":true"#),
        "{followed}"
    );
}

/// The keys that act: the sheet of keys, the engine's own log read from its file,
/// the question before a removal (answered no), and a stop.
fn act(top: &mut Top, engine: &FakeEngine) {
    top.press(b"?");
    until("? opens the sheet of keys", || {
        top.shows("open, wake, start") && top.shows("sleep the engine")
    });
    frame(top, "keys");
    top.press(b"\x1b");
    std::thread::sleep(Duration::from_millis(300));
    top.press(b"L");
    until("L reads the engine's log from its file", || {
        top.shows("engine › log") && top.shows("boot: kernel loaded")
    });
    frame(top, "the engine's log");
    top.press(b"\x1b");
    std::thread::sleep(Duration::from_millis(300));
    // build-tmp is stopped: ⌫ asks, and n takes the question back.
    top.press(b"G\x7f");
    until("⌫ asks before it removes", || {
        top.shows("Remove build-tmp?")
    });
    frame(top, "remove?");
    top.press(b"n");
    until("n takes the question back", || {
        !top.shows("Remove build-tmp?")
    });
    // x stops the sleeper as it is.
    top.press(b"gx");
    until("x asks for container.stop", || {
        ops(engine).iter().any(|o| o == "container.stop")
    });
    assert!(
        !ops(engine).iter().any(|o| o == "container.remove"),
        "a question answered no removes nothing"
    );
}

/// `s` on the sleeper hands the terminal to a shell: the view leaves its screen, the wait is named, the exec has a
/// terminal; when the engine closes the stream the view takes the screen back.
fn open_a_shell(top: &mut Top, engine: &FakeEngine) {
    let screens = |top: &Top, code: &str| top.screen().matches(code).count();
    top.press(b"s");
    until("s asks for an exec with a terminal", || {
        ops(engine).iter().any(|o| o == "container.exec")
    });
    let asked = engine
        .seen()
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
    let engine = FakeEngine::from_file(
        &run,
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/engine/top.ndjson"),
    )
    .unwrap();
    // The engine's own log, where the daemon keeps it under this home.
    let logs = sb.home().join("containers/logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(
        logs.join("engine.log"),
        "2026-12-04T09:00:00.000Z boot: kernel loaded\n",
    )
    .unwrap();
    let mut top = Top::open(&sb, &run);
    until("the stored state is drawn", || {
        ["shop-db-1", "asleep", "build-tmp", "exited", "[64"]
            .iter()
            .all(|w| top.has(w))
    });
    frame(&top, "the table, engine asleep");
    assert!(top.has("\x1b[?1049h"), "it takes the alternate screen");
    until("both streams are open", || {
        let ops = ops(&engine);
        ops.iter().any(|o| o == "events") && ops.iter().any(|o| o == "stats")
    });
    follows_from_where_it_read(&engine);
    // Moving, filtering and sorting are the view's own business.
    top.press(b"jk/db");
    until("the filter says how much it leaves", || top.has("clears"));
    // esc on its own (a terminal sends an escape and a key together for Alt), then a sort key.
    top.press(b"\x1b");
    std::thread::sleep(Duration::from_millis(300));
    top.press(b"3");
    std::thread::sleep(Duration::from_millis(300));
    read_the_log(&mut top, &engine);
    walk_the_screens(&mut top, &engine);
    let reads = [
        "engine.status",
        "container.list",
        "disk.usage",
        "events",
        "stats",
        "container.logs",
        "image.list",
        "volume.list",
        "disk.reclaim",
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
    act(&mut top, &engine);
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

/// An engine that takes the call and never says hello (stopped, stuck) does not keep the view from opening: it says for
/// how long nothing has answered, and `q` leaves.
#[test]
fn top_opens_on_an_engine_that_says_nothing_and_says_so() {
    let sb = Sandbox::new("top-silent");
    let run = sb.root.join("run");
    std::fs::create_dir_all(&run).unwrap();
    let _silent = std::os::unix::net::UnixListener::bind(run.join("engine.sock")).unwrap();
    let mut top = Top::open(&sb, &run);
    until("the view says that nothing has answered", || {
        top.shows("the engine has not answered for")
    });
    top.press(b"q");
    let (code, drawn) = top.ended();
    assert_eq!(code, Some(0), "{drawn}");
}

/// Without a terminal it refuses before it looks for an engine, and names what works in a pipe.
#[test]
fn top_in_a_pipe_refuses_and_names_status_w() {
    let sb = Sandbox::new("top-pipe");
    let out = fixture::program::doze(&sb.home())
        .args(["containers", "top"])
        .current_dir(sb.project())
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

/// What a stack's daemon was told to do, in order.
fn told(daemon: &FixtureDaemon) -> Vec<String> {
    daemon
        .requests()
        .into_iter()
        .filter(|r| ["on", "off", "wake", "sleep"].contains(&r.op.as_str()))
        .map(|r| format!("{} {}", r.op, r.db))
        .collect()
}

/// A doze stack's container: restart and sleep are asked of its stack's daemon, the engine is asked for nothing
/// behind the stack's back, and a sleep is left a sleep. Ctrl with a letter and pasted text do nothing.
#[test]
fn top_asks_a_stacks_daemon_to_restart_and_sleep_its_container() {
    let sb = Sandbox::new("top-stack");
    let run = sb.root.join("run");
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let engine = FakeEngine::from_file(&run, &fixtures.join("engine/top-stack.ndjson")).unwrap();
    let text = std::fs::read_to_string(fixtures.join("daemon/post.ndjson"))
        .unwrap()
        .replace("{sandbox}", &sb.root.display().to_string());
    let mut script = Script::parse("post", &text).unwrap();
    script.build.get_or_insert_with(doze_cli::ctx::build);
    let sock = StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl")).socket();
    std::fs::create_dir_all(sock.parent().unwrap()).unwrap();
    let daemon = FixtureDaemon::start(&sock, script).unwrap();

    let mut top = Top::open(&sb, &run);
    until("the stack's container is drawn", || top.shows("post-mail"));
    // Ctrl-X, Ctrl-R and a paste with the keys in it.
    top.press(b"\x18\x12\x1b[200~xRs\x1b[201~");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(told(&daemon), Vec::<String>::new());

    top.press(b"R");
    until("R turns it off, on and awake", || told(&daemon).len() >= 3);
    assert_eq!(told(&daemon), ["off mail", "on mail", "wake mail"]);

    std::thread::sleep(Duration::from_millis(300));
    top.press(b"\x0bsleep post\r");
    until("sleep is asked", || told(&daemon).len() >= 4);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        told(&daemon)[3..],
        ["sleep mail"],
        "nothing wakes it after: {:?}",
        told(&daemon)
    );
    let acted: Vec<_> = ops(&engine)
        .into_iter()
        .filter(|o| {
            ["container.stop", "container.start", "container.sleep"].contains(&o.as_str())
                || o == "engine.wake"
        })
        .collect();
    assert_eq!(acted, Vec::<String>::new());

    top.press(b"q");
    assert_eq!(top.ended().0, Some(0));
}

#[path = "support/top_by_hand.rs"]
mod by_hand;
