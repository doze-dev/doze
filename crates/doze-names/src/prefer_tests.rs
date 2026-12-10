//! [`Prefer::check`] on its own: which files make a program stand back. The state table (the resolver between a network
//! daemon and a stack's daemon) is in `prefer_table_tests.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::registry::tests::home;
use std::process::{Child, Command};

/// A stand-in for the network daemon's process: another live pid, started now. Killed (by its own pid) when dropped.
pub(crate) struct FakeProcess(Child);

impl FakeProcess {
    /// Started apart from [`crate::resolver::free_udp_addr`]'s socket, which it would otherwise keep (macOS).
    pub(crate) fn start() -> FakeProcess {
        crate::resolver::apart_from_free_ports(|| {
            FakeProcess(Command::new("sleep").arg("300").spawn().unwrap())
        })
    }

    pub(crate) fn pid(&self) -> u32 {
        self.0.id()
    }
}

impl Drop for FakeProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const ADDR: &str = "127.0.0.1:5323";

/// Writes `file` as the daemon `pid` would, its start as the system says it (or `start` when given).
pub(crate) fn record(file: &Path, pid: u32, addr: &str, start: Option<u64>) {
    // On macOS the start is read with a `ps`, started apart from a free port's socket as [`FakeProcess`] is.
    let start = start.unwrap_or_else(|| {
        crate::resolver::apart_from_free_ports(|| doze_os::process::started_at(pid))
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    });
    // Whole, as the daemon writes it (a write in place would not change the folder, so nobody would wake).
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, format!("{pid} {start} {addr}\n")).unwrap();
    std::fs::rename(tmp, file).unwrap();
}

/// Makes `file` look written `ago`.
pub(crate) fn age(file: &Path, ago: Duration) {
    std::fs::File::options()
        .write(true)
        .open(file)
        .unwrap()
        .set_modified(SystemTime::now() - ago)
        .unwrap();
}

#[tokio::test]
async fn no_file_a_bad_one_this_process_a_dead_pid_or_another_address_is_absent() {
    let h = home();
    let f = h.join(NETD_RESOLVER_FILE);
    let p = Prefer::at(f.clone(), ADDR);
    assert_eq!(p.check().await, Netd::Absent, "no file");
    std::fs::write(&f, "not a record\n").unwrap();
    assert_eq!(p.check().await, Netd::Absent, "not a record");
    record(&f, std::process::id(), ADDR, None);
    assert_eq!(p.check().await, Netd::Absent, "this very process");
    let dead = {
        let d = FakeProcess::start();
        record(&f, d.pid(), ADDR, None);
        d.pid()
    };
    assert_eq!(p.check().await, Netd::Absent, "a daemon that died ({dead})");
    let netd = FakeProcess::start();
    record(&f, netd.pid(), "127.0.0.1:9999", None);
    assert_eq!(
        p.check().await,
        Netd::Absent,
        "a daemon serving another address"
    );
}

#[tokio::test]
async fn a_live_daemon_is_starting_then_up() {
    let h = home();
    let f = h.join(NETD_RESOLVER_FILE);
    let netd = FakeProcess::start();
    record(&f, netd.pid(), ADDR, None);
    let p = Prefer::at(f.clone(), ADDR);
    assert_eq!(p.check().await, Netd::Starting);
    age(&f, FRESH + Duration::from_secs(1));
    assert_eq!(p.check().await, Netd::Up);
    assert_eq!(p.pid(), Some(netd.pid()));
    // Another home's daemon says nothing for this one.
    assert_eq!(Prefer::for_home(&home(), ADDR).check().await, Netd::Absent);
}

#[tokio::test]
async fn a_pid_now_another_process_is_not_the_daemon() {
    let h = home();
    let f = h.join(NETD_RESOLVER_FILE);
    let stranger = FakeProcess::start();
    // The file says the daemon started an hour before the live process with its number did.
    let then = SystemTime::now() - Duration::from_secs(3600);
    let secs = then.duration_since(UNIX_EPOCH).unwrap().as_secs();
    record(&f, stranger.pid(), ADDR, Some(secs));
    let p = Prefer::at(f, ADDR);
    assert_eq!(p.check().await, Netd::Absent);
    assert_eq!(p.pid(), None, "nothing confirmed");
}

#[tokio::test]
async fn a_start_that_cannot_be_read_is_not_the_daemon_and_is_asked_again() {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    fn unreadable(_: u32) -> Option<SystemTime> {
        CALLS.fetch_add(1, Ordering::Relaxed);
        None
    }
    let h = home();
    let f = h.join(NETD_RESOLVER_FILE);
    let netd = FakeProcess::start();
    record(&f, netd.pid(), ADDR, None);
    let p = Prefer::at(f, ADDR).with_started(unreadable);
    assert_eq!(p.check().await, Netd::Absent);
    assert_eq!(p.check().await, Netd::Absent);
    assert_eq!(
        CALLS.load(Ordering::Relaxed),
        2,
        "a failure is not remembered"
    );
}

#[tokio::test]
async fn the_start_is_asked_once_per_daemon() {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    fn counted(pid: u32) -> Option<SystemTime> {
        CALLS.fetch_add(1, Ordering::Relaxed);
        doze_os::process::started_at(pid)
    }
    let h = home();
    let f = h.join(NETD_RESOLVER_FILE);
    let netd = FakeProcess::start();
    record(&f, netd.pid(), ADDR, None);
    let p = Prefer::at(f.clone(), ADDR).with_started(counted);
    for _ in 0..3 {
        assert_eq!(p.check().await, Netd::Starting);
    }
    assert_eq!(CALLS.load(Ordering::Relaxed), 1);
    assert_eq!(p.looks(), 3);
    // A restarted daemon is another, asked afresh.
    let again = FakeProcess::start();
    record(&f, again.pid(), ADDR, None);
    assert_eq!(p.check().await, Netd::Starting);
    assert_eq!(CALLS.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn a_daemon_found_not_answering_is_never_stood_back_for_again() {
    let h = home();
    let f = h.join(NETD_RESOLVER_FILE);
    let netd = FakeProcess::start();
    record(&f, netd.pid(), ADDR, None);
    age(&f, FRESH * 2);
    let p = Prefer::at(f.clone(), ADDR);
    assert_eq!(p.check().await, Netd::Up);
    p.not_serving();
    assert_eq!(p.check().await, Netd::Absent);
    let again = FakeProcess::start();
    record(&f, again.pid(), ADDR, None);
    assert_eq!(p.check().await, Netd::Starting, "a new daemon is another");
}

#[tokio::test]
async fn the_daemon_writes_its_record_and_removes_only_its_own() {
    let h = home();
    let f = h.join(NETD_RESOLVER_FILE);
    write_resolver_file(&f, ADDR).unwrap();
    let text = std::fs::read_to_string(&f).unwrap();
    assert!(
        text.starts_with(&format!("{} ", std::process::id())),
        "{text}"
    );
    assert!(text.trim_end().ends_with(ADDR), "{text}");
    remove_resolver_file(&f);
    assert!(!f.exists());
    record(&f, 1, ADDR, Some(0));
    remove_resolver_file(&f);
    assert!(f.exists(), "a newer daemon's file stays");
}

#[path = "prefer_table_tests.rs"]
mod table;
