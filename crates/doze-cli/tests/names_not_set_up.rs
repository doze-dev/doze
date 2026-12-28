//! A first `doze up` on a machine that was not set up for names (docs/port/names/default.md), with a real daemon: the
//! project starts, two blocks at one port are both reached, everybody is told the same address, nobody is asked for
//! anything, and one line says what to do for names.
#![cfg(unix)] // the services are shell lines
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)] // test code

#[path = "support/ended.rs"]
mod ended;
#[path = "support/program.rs"]
mod program;

use doze_daemon::ctl::{self, RunDir};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

/// The tests here take turns: each looks for free ports and then has others listen at them.
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Project {
    root: PathBuf,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = ended::stop(&RunDir::of(&self.root.join("d")));
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Project {
    fn new(tag: &str, hcl: impl Fn(&Path) -> String) -> Project {
        let root = std::env::temp_dir().join(format!("dzno{tag}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("shop")).unwrap();
        let root = root.canonicalize().unwrap();
        std::fs::write(root.join("shop/doze.hcl"), hcl(&root)).unwrap();
        Project { root }
    }

    /// `doze <args>`: how it ended, and all it said.
    fn doze(&self, args: &[&str]) -> (Option<i32>, String) {
        let out = program::doze(&self.root.join("h"))
            .args(args)
            .current_dir(self.root.join("shop"))
            .env("NO_COLOR", "1")
            .env_remove("DOZE_ZONE")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].map(|b| String::from_utf8_lossy(&b).into_owned());
        (out.status.code(), said.concat())
    }
}

/// A port with the next ones free as well, `all` in all, and this test's until the process ends. They are from a range that
/// neither the system nor doze gives anybody, and each has a file that is locked by whoever has the port: the same files as
/// doze-daemon's tests use (`own_port`).
fn free(all: u16) -> u16 {
    static HELD: std::sync::Mutex<Vec<std::fs::File>> = std::sync::Mutex::new(Vec::new());
    let locks = std::env::temp_dir().join("doze-test-ports");
    std::fs::create_dir_all(&locks).unwrap();
    let own = |port: u16| {
        let lock = std::fs::File::create(locks.join(port.to_string())).unwrap();
        let ours = lock.try_lock().is_ok() && TcpListener::bind(("127.0.0.1", port)).is_ok();
        ours.then_some(lock)
    };
    for first in (14_000..19_000 - all).step_by(usize::from(all)) {
        if let Some(locks) = (first..first + all).map(own).collect::<Option<Vec<_>>>() {
            HELD.lock().unwrap().extend(locks);
            return first;
        }
    }
    panic!("no {all} ports in a row between 14000 and 19000");
}

fn block(name: &str, port: u16) -> String {
    format!(
        "service \"{name}\" {{\n  run   = \"echo up; exec sleep 600\"\n  port  = {port}\n  ready = log(\"up\")\n  url   = \"postgres://$HOST:$PORT/{name}\"\n}}\n"
    )
}

/// Another program has the port that the second would be given: it gets the one after, everybody is told so, and a stack
/// that runs is not taken for a changed one because its own ports are not free.
#[test]
fn a_port_that_another_program_has_is_passed_over() {
    let _turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let port = free(3);
    let _other = TcpListener::bind(("127.0.0.1", port + 1)).unwrap();
    let p = Project::new("other", |root| {
        let dir = root.join("d");
        let head = format!("stack = \"shop\"\ndata_dir = \"{}\"\n", dir.display());
        [head, block("db", port), block("reports", port)].concat()
    });
    let (code, said) = p.doze(&["up"]);
    assert_eq!(code, Some(0), "{said}");
    let moved = format!("reports is at port {} here, not {port}", port + 2);
    let why = format!("another program has {}", port + 1);
    assert!(said.contains(&moved) && said.contains(&why), "{said}");
    std::net::TcpStream::connect(("127.0.0.1", port + 2)).unwrap();
    let at = format!("postgres://127.0.0.1:{}/reports", port + 2);
    assert_eq!(p.doze(&["url", "reports"]).1.trim(), at);
    let pid = || ctl::pid(&RunDir::of(&p.root.join("d")));
    let was = pid();
    let (code, said) = p.doze(&["up"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("changed since"), "{said}");
    assert_eq!((pid(), was.is_some()), (was, true));
}

/// A block leaves the file while the stack runs, and another comes: what `up` says of each port is where it is.
#[test]
fn an_edit_moves_no_block_and_up_says_where_each_is() {
    let _turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let port = free(5);
    let file = |root: &Path, names: &[&str]| {
        let dir = root.join("d");
        let head = format!("stack = \"shop\"\ndata_dir = \"{}\"\n", dir.display());
        let all = names.iter().map(|n| block(n, port));
        std::iter::once(head).chain(all).collect::<String>()
    };
    let p = Project::new("edit", |root| file(root, &["db", "a", "b", "c"]));
    let says = |all: &[(&str, u16)]| {
        let (code, said) = p.doze(&["up"]);
        assert_eq!(code, Some(0), "{said}");
        for (name, at) in all {
            let moved = format!("{name} is at port {at} here, not {port}");
            assert!(said.contains(&moved), "{moved}: {said}");
            let url = format!("postgres://127.0.0.1:{at}/{name}");
            assert_eq!(p.doze(&["url", name]).1.trim(), url);
            std::net::TcpStream::connect(("127.0.0.1", *at)).unwrap();
        }
        assert_eq!(said.matches(" here, not ").count(), all.len(), "{said}");
        assert!(!said.contains("other program"), "{said}");
    };
    says(&[("a", port + 1), ("b", port + 2), ("c", port + 3)]);
    std::fs::write(
        p.root.join("shop/doze.hcl"),
        file(&p.root, &["db", "b", "c", "new"]),
    )
    .unwrap();
    says(&[("b", port + 2), ("c", port + 3), ("new", port + 1)]);
}

/// What a daemon that ran gave is not known, so what is said before the next one starts is wrong: the person hears what that
/// one did.
#[test]
fn what_up_says_of_a_port_is_what_the_new_daemon_did() {
    let _turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let port = free(3);
    let file = |root: &Path, names: &[&str]| {
        let dir = root.join("d");
        let head = format!("stack = \"shop\"\ndata_dir = \"{}\"\n", dir.display());
        let all = names.iter().map(|n| block(n, port));
        std::iter::once(head).chain(all).collect::<String>()
    };
    let p = Project::new("did", |root| file(root, &["db"]));
    let (code, said) = p.doze(&["up"]);
    assert_eq!(code, Some(0), "{said}");
    let run = RunDir::of(&p.root.join("d"));
    std::fs::remove_file(run.path().join("ports.given")).unwrap();
    let _other = TcpListener::bind(("127.0.0.1", port + 1)).unwrap();
    std::fs::write(p.root.join("shop/doze.hcl"), file(&p.root, &["db", "a"])).unwrap();
    let foreseen = p.doze(&["up", "--dry-run"]).1;
    assert!(
        foreseen.contains(&format!("a is at port {} here", port + 1)),
        "this shows nothing: {foreseen}"
    );
    let (code, said) = p.doze(&["up"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains(&format!("a is at port {} here", port + 2)),
        "{said}"
    );
    assert!(
        !said.contains(&format!("a is at port {} here", port + 1)),
        "{said}"
    );
}

#[test]
fn a_first_up_starts_everything_at_127_0_0_1_and_says_the_command() {
    let _turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let port = free(2);
    let p = Project::new("setup", |root| {
        format!(
            "stack = \"shop\"\ndata_dir = \"{}\"\n{}{}app \"api\" {{\n  run = \"echo api is told $REPORTS; exec sleep 600\"\n  env = {{ REPORTS = service.reports.url }}\n}}\n",
            root.join("d").display(),
            block("db", port),
            block("reports", port),
        )
    });
    let (code, said) = p.doze(&["up"]);
    assert_eq!(code, Some(0), "{said}");
    let line = ".doze names aren't set up on this machine, so everything is at 127.0.0.1 and its port. To use names: doze dns-setup";
    assert_eq!(said.matches(line).count(), 1, "one line: {said}");
    let moved = format!("reports is at port {} here, not {port}", port + 1);
    assert!(said.contains(&moved), "{said}");
    assert!(
        !said.contains(".shop.doze"),
        "no name that leads nowhere: {said}"
    );

    let reports = format!("postgres://127.0.0.1:{}/reports", port + 1);
    assert_eq!(p.doze(&["url", "reports"]).1.trim(), reports);
    assert_eq!(
        p.doze(&["url", "db"]).1.trim(),
        format!("postgres://127.0.0.1:{port}/db")
    );
    assert!(p.doze(&["env", "reports"]).1.contains(&reports));
    let (_, logs) = p.doze(&["logs", "api"]);
    assert!(logs.contains(&format!("api is told {reports}")), "{logs}");
    // Once for a project: one who does without names is not told each time.
    let (_, status) = p.doze(&["status"]);
    assert!(
        !status.contains(line) && !status.contains(".shop.doze"),
        "{status}"
    );
    let (code, again) = p.doze(&["up"]);
    assert_eq!((code, again.contains(line)), (Some(0), false), "{again}");
    let (_, json) = p.doze(&["--json", "status"]);
    assert!(!json.contains(".shop.doze"), "{json}");
    // The same file has no mistake in it.
    let (code, lint) = p.doze(&["lint"]);
    assert_eq!(code, Some(0), "{lint}");
    // Both are there to connect to.
    for at in [port, port + 1] {
        std::net::TcpStream::connect(("127.0.0.1", at)).unwrap();
    }
    let (code, said) = p.doze(&["down"]);
    assert_eq!(code, Some(0), "{said}");
}
