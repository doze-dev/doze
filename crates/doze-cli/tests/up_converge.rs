//! `doze up` converges a running stack with doze.hcl (owner, 9 Dec: a `container` block merged into a running stack
//! was refused as "not declared" until `doze down && doze up`). The daemon reads doze.hcl when it starts, so `up`
//! restarts it when the file's blocks differ from the ones it started with, and brings back what was awake.
//!
//! A state table over what changed in the file, each row against the running daemon: the daemon restarted or not,
//! what is awake after, what was said. Then idempotence: an `up` with nothing changed restarts nothing. App blocks
//! stand for every kind: the restart is the same whatever the block (a container block needs the engine, which CI has
//! not got).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use std::path::{Path, PathBuf};

/// Stops the stack's daemon whatever the test did.
struct Reap(PathBuf, PathBuf);

impl Drop for Reap {
    fn drop(&mut self) {
        if let Some(pid) = daemon(&self.0, &self.1).filter(|p| doze_os::process::alive(*p)) {
            let _ = doze_os::process::terminate(pid);
        }
    }
}

fn daemon(home: &Path, config: &Path) -> Option<u32> {
    let key = doze_projects::StackKey::for_config(home, config);
    doze_projects::daemon_pid(&key).map(|p| p.pid)
}

/// An app block that writes `marker` with `word` and stays up.
fn app(name: &str, marker: &Path, word: &str) -> String {
    format!(
        "app \"{name}\" {{\n  run = \"echo {word} > {} && exec sleep 600\"\n}}\n",
        marker.display()
    )
}

/// A stack in a sandbox, its doze.hcl rewritten between runs of the real `doze`.
struct Stack {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
    config: PathBuf,
    head: String,
}

impl Stack {
    fn new() -> Stack {
        let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
        host.daemon_exe = Some(PathBuf::from(env!("CARGO_BIN_EXE_doze")));
        let config = sb.project().join("doze.hcl");
        let head = format!("stack = \"shop\"\nhome = \"{}\"\n\n", sb.home().display());
        Stack {
            sb,
            host,
            config,
            head,
        }
    }

    fn write(&self, blocks: &[String]) {
        std::fs::write(&self.config, format!("{}{}", self.head, blocks.concat())).unwrap();
    }

    /// `doze up --all` and `args`, which must exit 0.
    fn up(&self, args: &[&str]) -> fixture::Ran {
        let mut all = vec!["up", "--all"];
        all.extend_from_slice(args);
        let r = fixture::run(&self.sb, &self.host, Terminals::default(), false, &all);
        assert_eq!(r.code, 0, "doze {all:?}\n{}\n{}", r.stdout, r.stderr);
        r
    }

    fn daemon(&self) -> Option<u32> {
        daemon(&self.sb.home(), &self.config)
    }

    fn marker(&self, name: &str) -> PathBuf {
        self.sb.root.join(format!("{name}.ran"))
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.marker(name))
            .unwrap_or_default()
            .trim()
            .to_owned()
    }

    /// An `up` that must leave the daemon as it is: nothing changed in the file.
    fn up_unchanged(&self) {
        let before = self.daemon();
        let r = self.up(&[]);
        assert_eq!(self.daemon(), before, "restarted with nothing changed");
        assert!(
            !r.stderr.contains("restarted the doze daemon"),
            "{}",
            r.stderr
        );
    }

    /// An `up` that must restart the daemon, saying `why`.
    fn up_restarted(&self, why: &str) -> fixture::Ran {
        let before = self.daemon();
        let r = self.up(&[]);
        assert!(r.stderr.contains(why), "{}", r.stderr);
        assert_ne!(self.daemon(), before, "not restarted");
        r
    }
}

/// A stack whose folder leaves no room for a socket's path is told so, with the length and the ways out, before
/// anything is written or started; what is at fault is no bug of doze's.
#[cfg(unix)]
#[test]
fn a_folder_too_long_for_a_socket_is_said_with_what_to_do() {
    let s = Stack::new();
    let long = s.sb.root.join("d".repeat(120));
    let head = format!("data_dir = \"{}\"\n", long.display());
    std::fs::write(&s.config, head + &app("api", &s.marker("api"), "one")).unwrap();
    let len = long.join("run/doze.admin.sock").as_os_str().len();
    for args in [
        &["up", "--all"][..],
        &["up", "--all", "--dry-run"],
        &["wake", "api"],
    ] {
        let r = fixture::run(&s.sb, &s.host, Terminals::default(), false, args);
        assert_ne!(r.code, 0, "{args:?}");
        for part in [
            &format!("is {len} bytes"),
            "at most",
            "data_dir",
            "DOZE_HOME",
        ] {
            assert!(r.stderr.contains(part), "{part} is not in {}", r.stderr);
        }
        assert!(!r.stderr.contains("doze bug"), "{}", r.stderr);
    }
    assert!(!long.exists(), "nothing is made for it");
}

#[test]
fn up_restarts_the_daemon_only_when_doze_hcl_changed_and_brings_back_what_was_awake() {
    if !Path::new("/bin/sh").exists() || !setup::sockets() {
        return; // the apps' run lines go through `sh -c`; Windows runs commands its own way (W)
    }
    let s = Stack::new();
    let _reap = Reap(s.sb.home(), s.config.clone());
    let (web, search) = (s.marker("web"), s.marker("search"));
    s.write(&[app("web", &web, "one")]);
    s.up(&[]);
    // Row: nothing changed (idempotence).
    s.up_unchanged();
    // Row: a block added. A dry run says the restart and does nothing; then up restarts and both are awake.
    s.write(&[app("web", &web, "one"), app("search", &search, "new")]);
    let before = s.daemon();
    let dry = s.up(&["--dry-run"]);
    assert!(dry.stdout.contains("restart the daemon"), "{}", dry.stdout);
    assert!(
        dry.stdout.contains("search is new in doze.hcl"),
        "{}",
        dry.stdout
    );
    assert_eq!(s.daemon(), before, "a dry run restarted");
    let r = s.up_restarted("restarted the doze daemon: search is new in doze.hcl");
    assert!(
        r.stdout.contains("✓ search awake") && r.stdout.contains("✓ web awake"),
        "{}",
        r.stdout
    );
    assert_eq!(s.read("search"), "new");
    // Row: a block changed. Its new run line runs.
    s.write(&[app("web", &web, "two"), app("search", &search, "new")]);
    s.up_restarted("web changed in doze.hcl");
    assert_eq!(s.read("web"), "two");
    // Row: a block taken out. The rest comes back; the one taken out is not asked for.
    s.write(&[app("web", &web, "two")]);
    let r = s.up_restarted("search was taken out of doze.hcl");
    assert!(
        r.stdout.contains("✓ web awake") && !r.stdout.contains("search"),
        "{}",
        r.stdout
    );
    // Converged: another up changes nothing.
    s.up_unchanged();
    let down = fixture::run(&s.sb, &s.host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
}

/// A shared container merged into a running stack: this doze cannot start such a stack, so nothing of it is stopped. The
/// plan says so too, and once the block is out, `up` goes on as before.
#[test]
fn up_refuses_a_stack_that_gained_a_shared_container_before_it_stops_anything() {
    if !Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let s = Stack::new();
    let _reap = Reap(s.sb.home(), s.config.clone());
    let web = s.marker("web");
    s.write(&[app("web", &web, "one")]);
    s.up(&[]);
    let before = s.daemon();
    assert!(before.is_some());
    s.write(&[
        app("web", &web, "two"),
        "container \"db\" {\n  image = \"postgres:18\"\n  shared = true\n}\n".to_owned(),
    ]);
    for args in [
        &["up"][..],
        &["up", "web"],
        &["up", "--dry-run"],
        &["up", "--all"],
    ] {
        let r = fixture::run(&s.sb, &s.host, Terminals::default(), false, args);
        assert_ne!(r.code, 0, "{args:?}: {}", r.stdout);
        for words in [
            "container \"db\": this doze cannot run one container for several projects yet",
            "take shared = true out, and give the container its port: it is then this project's own",
        ] {
            assert!(r.stderr.contains(words), "{args:?}: {}", r.stderr);
        }
        assert_eq!(s.daemon(), before, "{args:?} stopped the daemon");
    }
    assert_eq!(s.read("web"), "one", "web runs as it did");
    s.write(&[app("web", &web, "one")]);
    s.up_unchanged();
}

impl Stack {
    /// `doze <args>` against the running stack, which must refuse with each of `words` and leave the stack as it was:
    /// the daemon `before` still there, `web` still up in it.
    fn refused(&self, args: &[&str], before: Option<u32>, words: &[&str]) {
        let r = fixture::run(&self.sb, &self.host, Terminals::default(), false, args);
        assert_eq!(r.code, 5, "{args:?}\n{}\n{}", r.stdout, r.stderr);
        for w in words {
            assert!(r.stderr.contains(w), "{args:?}: no {w:?} in {}", r.stderr);
        }
        assert!(
            before.is_some_and(doze_os::process::alive) && self.daemon() == before,
            "{args:?} stopped the daemon"
        );
        assert_eq!(self.state("web"), "active", "{args:?} stopped web");
    }

    /// What the running daemon says of `name`.
    fn state(&self, name: &str) -> String {
        let key = doze_projects::StackKey::for_config(&self.sb.home(), &self.config);
        let snap = doze_control::Client::socket(key.socket())
            .dial()
            .and_then(|c| c.snapshot())
            .unwrap();
        let found = snap.instances.into_iter().find(|v| v.name == name);
        found.map(|v| v.state).unwrap_or_default()
    }
}

/// An app block on `port`.
fn on_port(name: &str, port: u16) -> String {
    format!("app \"{name}\" {{\n  run  = \"exec sleep 600\"\n  port = {port}\n}}\n")
}

/// What only the whole load finds, not the shape `up` reads: two blocks on one port. The new daemon would refuse the
/// file, so the old one is not stopped for it, and nothing is remembered of the `up`.
#[test]
fn up_refuses_a_file_the_new_daemon_would_not_load_before_it_stops_anything() {
    if !Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let s = Stack::new();
    let _reap = Reap(s.sb.home(), s.config.clone());
    let names_off = "defaults {\n  names = false\n}\n".to_owned();
    let web = app("web", &s.marker("web"), "one");
    s.write(&[names_off.clone(), web.clone()]);
    s.up(&[]);
    let before = s.daemon();
    s.write(&[
        names_off.clone(),
        web.clone(),
        on_port("a", 7711),
        on_port("b", 7711),
    ]);
    for args in [
        &["up", "--all"][..],
        &["up", "web"],
        &["up", "--dry-run"],
        &["up", "--all", "--timeout", "5s"],
    ] {
        s.refused(args, before, &["port conflict", "nothing was stopped"]);
    }
    assert_eq!(s.read("web"), "one", "web runs as it did");
    s.write(&[names_off, web]);
    s.up_unchanged();
}

/// A stack started with a `--var` that has no default is judged with this command's own: without it the file does not
/// load and nothing is stopped; with it the daemon restarts, unless the rest of the file is refused.
#[test]
fn up_judges_the_file_with_its_own_vars() {
    if !Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let s = Stack::new();
    let _reap = Reap(s.sb.home(), s.config.clone());
    let top = "variable \"word\" {}\ndefaults {\n  names = false\n}\n".to_owned();
    let web = app("web", &s.marker("web"), "${var.word}");
    s.write(&[top.clone(), web.clone()]);
    s.up(&["--var", "word=one"]);
    assert_eq!(s.read("web"), "one");
    let before = s.daemon();
    s.write(&[top.clone(), web.clone(), on_port("a", 7712)]);
    s.refused(&["up", "--all"], before, &["word"]);
    s.write(&[
        top.clone(),
        web.clone(),
        on_port("a", 7712),
        on_port("b", 7712),
    ]);
    let with = ["up", "--all", "--var", "word=two"];
    s.refused(&with, before, &["port conflict", "nothing was stopped"]);
    s.write(&[top, web]);
    s.up(&["--var", "word=two"]);
    assert_ne!(s.daemon(), before, "not restarted");
    assert_eq!(s.read("web"), "two");
}

/// The daemon reads the project's `.env` as `doze up` does: an app gets its value, an edit to a value a block reads is
/// a changed block, and an edit to anything else there is none.
#[test]
fn an_edit_to_dotenv_is_an_edit_to_the_block_that_reads_it() {
    if !Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let s = Stack::new();
    let _reap = Reap(s.sb.home(), s.config.clone());
    let web = s.marker("web");
    let dotenv = |text: &str| std::fs::write(s.sb.project().join(".env"), text).unwrap();
    dotenv("DZ_WORD=one\n");
    s.write(&[app("web", &web, "${env(\"DZ_WORD\")}")]);
    s.up(&[]);
    assert_eq!(s.read("web"), "one");
    s.up_unchanged();
    dotenv("DZ_WORD=one # still\nOTHER=1\n");
    s.up_unchanged();
    dotenv("DZ_WORD=two\n");
    s.up_restarted("web changed in doze.hcl");
    assert_eq!(s.read("web"), "two");
    s.up_unchanged();
    let down = fixture::run(&s.sb, &s.host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
}
