//! `names: resolver`: who answers for the zone, and whether the network daemon is standing by for a program that will
//! never hand the resolver back. A `sleep` stands in for the network daemon (its start is read like the daemon's).
// Unix: no network daemon runs on Windows, and a process's start is read from /proc or ps.
#![cfg(unix)]

use super::resolver;
use crate::State;
use doze_names::Entry;
use doze_names::prefer::{NETD_OWNER, NETD_RESOLVER_FILE};
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The stand-in for the network daemon, killed when the test ends.
struct Netd(Child);

impl Netd {
    fn start() -> Netd {
        Netd(Command::new("sleep").arg("300").spawn().unwrap())
    }
    fn pid(&self) -> u32 {
        self.0.id()
    }
    fn start_secs(&self) -> u64 {
        doze_os::process::started_at(self.pid())
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }
}

impl Drop for Netd {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The daemon's record in `home`, written `ago` before now, naming `pid` started at `start`.
fn record(home: &Path, pid: u32, start: u64, ago: Duration) {
    let file = home.join(NETD_RESOLVER_FILE);
    std::fs::write(&file, format!("{pid} {start} 127.0.0.1:5323\n")).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(SystemTime::now() - ago)
        .unwrap();
}

/// The stack `name` at `config`, whose daemon is `pid`.
fn stack(home: &Path, name: &str, config: &str, pid: u32) {
    let dir = home.join("projects").join(format!("{name}-0123abcd"));
    std::fs::create_dir_all(dir.join("run")).unwrap();
    std::fs::write(dir.join("run").join("doze.pid"), format!("{pid}\n")).unwrap();
    std::fs::write(
        dir.join("project.json"),
        format!(r#"{{"schema":1,"config":"{config}","name":"{name}"}}"#),
    )
    .unwrap();
}

fn holder(owner: &str, pid: u32) -> Entry {
    Entry {
        pid: i64::from(pid),
        owner: owner.into(),
        target: "127.0.0.1:5323".into(),
        ..Entry::default()
    }
}

const UP: Duration = Duration::from_secs(30);

/// The daemon's record: its pid, its start's offset from the stand-in's real start, and how long ago it was written.
type Rec = Option<(u32, i64, Duration)>;

/// The state table: (case, the daemon's record, who holds the resolver, the line's state).
fn cases(netd: u32, gone: u32, me: u32) -> [(&'static str, Rec, Entry, State); 7] {
    [
        ("no daemon recorded", None, holder("doze", me), State::Ok),
        (
            "the daemon holds it",
            Some((netd, 0, UP)),
            holder(NETD_OWNER, netd),
            State::Ok,
        ),
        (
            "the daemon is starting (under FRESH): the program is handing back",
            Some((netd, 0, Duration::from_secs(2))),
            holder("doze", me),
            State::Ok,
        ),
        (
            "the recorded daemon is gone",
            Some((gone, 0, UP)),
            holder("doze", me),
            State::Ok,
        ),
        (
            "the record's pid is another process now (its start differs)",
            Some((netd, -3600, UP)),
            holder("doze", me),
            State::Ok,
        ),
        (
            "the daemon is up and a program from before #217 holds it",
            Some((netd, 0, UP)),
            holder("doze", me),
            State::Warn,
        ),
        (
            "the daemon is up and a doze-aws from before #217 holds it",
            Some((netd, 0, UP)),
            holder("doze-aws", me),
            State::Warn,
        ),
    ]
}

/// Every case, each asked twice (the check changes nothing, so the second answer is the first).
#[test]
fn the_resolver_line_by_who_holds_it_and_what_the_daemon_is() {
    let me = std::process::id();
    let netd = Netd::start();
    let gone = {
        let mut c = Command::new("true").spawn().unwrap();
        let pid = c.id();
        c.wait().unwrap();
        pid
    };
    for (case, rec, h, want) in cases(netd.pid(), gone, me) {
        let home = tempfile::tempdir().unwrap();
        if let Some((pid, off, ago)) = rec {
            let start = netd.start_secs().saturating_add_signed(off);
            record(home.path(), pid, start, ago);
        }
        let first = resolver(home.path(), &h);
        let second = resolver(home.path(), &h);
        assert_eq!(first, second, "{case}: asked twice");
        assert_eq!(first.state, want, "{case}: {}", first.detail);
        assert_eq!(first.name, "names: resolver", "{case}");
        assert!(
            first
                .detail
                .starts_with(&format!("{} (pid {}) is answering .doze", h.owner, h.pid)),
            "{case}: {}",
            first.detail
        );
        if want == State::Warn {
            assert!(
                first
                    .detail
                    .contains(&format!("not the network daemon (pid {})", netd.pid())),
                "{case}: {}",
                first.detail
            );
            assert!(
                first.detail.contains(&format!("restart pid {me}")),
                "{case}: {}",
                first.detail
            );
        }
    }
}

/// A stack's daemon holding it is named by the stack, so the person knows which one to restart.
#[test]
fn a_stack_holding_it_is_named() {
    let me = std::process::id();
    let netd = Netd::start();
    let home = tempfile::tempdir().unwrap();
    record(home.path(), netd.pid(), netd.start_secs(), UP);
    stack(home.path(), "shop", "/w/shop/doze.hcl", me + 1);
    stack(home.path(), "market", "/w/market/doze.hcl", me);
    let c = resolver(home.path(), &holder("doze", me));
    assert_eq!(c.state, State::Warn, "{}", c.detail);
    assert!(
        c.detail
            .contains("restart the stack market (/w/market/doze.hcl) (doze down, then doze up)"),
        "{}",
        c.detail
    );
}
