//! A first `doze up` on a machine that was not set up for names (docs/port/names/default.md), with a real daemon: the
//! project starts, two blocks at one port are both reached, everybody is told the same address, nobody is asked for
//! anything, and one line says what to do for names.
#![cfg(unix)] // the services are shell lines
#![allow(clippy::unwrap_used, clippy::indexing_slicing)] // test code

use doze_daemon::ctl::{self, RunDir};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Project {
    root: PathBuf,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = ctl::stop(&RunDir::of(&self.root.join("d")));
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Project {
    fn new(hcl: impl Fn(&Path) -> String) -> Project {
        let root = std::env::temp_dir().join(format!("dznosetup-{}", std::process::id()));
        std::fs::create_dir_all(root.join("shop")).unwrap();
        let root = root.canonicalize().unwrap();
        std::fs::write(root.join("shop/doze.hcl"), hcl(&root)).unwrap();
        Project { root }
    }

    /// `doze <args>`: how it ended, and all it said.
    fn doze(&self, args: &[&str]) -> (Option<i32>, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_doze"))
            .args(args)
            .current_dir(self.root.join("shop"))
            .env("DOZE_HOME", self.root.join("h"))
            .env("NO_COLOR", "1")
            .env_remove("DOZE_ZONE")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].map(|b| String::from_utf8_lossy(&b).into_owned());
        (out.status.code(), said.concat())
    }
}

/// A port with the next one free as well.
fn two_free() -> u16 {
    loop {
        let first = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = first.local_addr().unwrap().port();
        if port < u16::MAX && TcpListener::bind(("127.0.0.1", port + 1)).is_ok() {
            return port;
        }
    }
}

#[test]
fn a_first_up_starts_everything_at_127_0_0_1_and_says_the_command() {
    let port = two_free();
    let block = |name: &str| {
        format!(
            "service \"{name}\" {{\n  run   = \"echo up; exec sleep 600\"\n  port  = {port}\n  ready = log(\"up\")\n  url   = \"postgres://$HOST:$PORT/{name}\"\n}}\n"
        )
    };
    let p = Project::new(|root| {
        format!(
            "stack = \"shop\"\ndata_dir = \"{}\"\n{}{}app \"api\" {{\n  run = \"echo api is told $REPORTS; exec sleep 600\"\n  env = {{ REPORTS = service.reports.url }}\n}}\n",
            root.join("d").display(),
            block("db"),
            block("reports"),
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
    let (_, status) = p.doze(&["status"]);
    assert!(
        status.contains(line) && !status.contains(".shop.doze"),
        "{status}"
    );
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
