//! The state table for the resolver: the network daemon alive (answering or not) or dead, a stack's daemon holding or
//! standing by, the network daemon restarting part-way. The network daemon ends as the holder whenever it answers, the
//! stack's daemon holds only while it does not, the two never hold at once, and the socket is held by nobody for no
//! longer than [`WINDOW`]. Every row runs twice on the same home and address, so a row leaves nothing behind that
//! changes the next.
//!
//! Both peers run in this process, as the resolver's own tests do; the network daemon's record names a `sleep`
//! ([`FakeProcess`]), so the stack's daemon sees a live daemon that is not itself. A free loopback port and a private
//! home each: nothing here reaches the machine's zone.

use super::{FakeProcess, age, record};
use crate::Registry;
use crate::pool::LOOPBACK;
use crate::prefer::{FRESH, NETD_OWNER, NETD_RESOLVER_FILE, Prefer};
use crate::registry::tests::home;
use crate::resolver::{self, Resolver, ResolverConfig, free_udp_addr};
use crate::standby::{RETRY, SOON, SOON_TRIES};
use crate::upstream::Upstreams;
use crate::wire::TYPE_A;
use crate::wire::tests::query;
use doze_os::fs::Watch;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

/// The longest the socket may be held by nobody across a change: the quick retries, and room for a slow shared runner
/// (macOS CI) to schedule the test.
const WINDOW: Duration = Duration::from_millis(SOON.as_millis() as u64 * SOON_TRIES as u64 + 1500);

/// Where nothing is watched (Linux) a program that stood back looks again on the short timer.
fn takeover_limit() -> Duration {
    if Watch::notifies() {
        WINDOW
    } else {
        RETRY + WINDOW
    }
}

/// A private zone: its home, and where its resolver listens.
#[derive(Clone, Debug)]
struct Place {
    home: PathBuf,
    dns: SocketAddr,
}

impl Place {
    fn new() -> Place {
        Place {
            home: home(),
            dns: free_udp_addr().unwrap(),
        }
    }

    fn file(&self) -> PathBuf {
        self.home.join(NETD_RESOLVER_FILE)
    }

    /// A new file each time, one change to the folder (a write into a file in place changes nothing there).
    fn poke(&self) {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        std::fs::write(self.home.join(format!("poke-{n}")), "x").unwrap();
    }

    fn serve(&self, owner: &str, prefer: Option<Arc<Prefer>>) -> Resolver {
        let mut reg = Registry::open(&self.home, owner);
        reg.net = LOOPBACK;
        let mut c = ResolverConfig::from_registry(&reg);
        c.addr = self.dns.to_string();
        c.upstreams = Arc::new(Upstreams::fixed(vec![]));
        c.prefer = prefer;
        resolver::serve(c)
    }

    /// A stack's daemon: stands back for the network daemon serving this home and address.
    fn daemon(&self) -> Resolver {
        self.serve("doze", Some(Arc::new(self.prefer())))
    }

    fn prefer(&self) -> Prefer {
        Prefer::at(self.file(), &self.dns.to_string())
    }
}

/// The network daemon: its record written first (naming a live process that is not this one), then its socket.
struct Netd {
    process: FakeProcess,
    peer: Resolver,
    file: PathBuf,
}

impl Netd {
    fn start(p: &Place) -> Netd {
        let process = FakeProcess::start();
        record(&p.file(), process.pid(), &p.dns.to_string(), None);
        Netd {
            process,
            peer: p.serve(NETD_OWNER, None),
            file: p.file(),
        }
    }

    /// Asked to stop (launchd's SIGTERM): it removes its record, then exits, writing nothing else.
    async fn term(self) {
        std::fs::remove_file(&self.file).unwrap();
        self.peer.kill().await;
        drop(self.process);
    }

    /// `kill -9`: nothing written, the record stays naming a dead process.
    async fn kill9(self) {
        self.peer.kill().await;
        drop(self.process);
    }
}

/// Waits until the network daemon holds (`netd_holds`) or the stack's daemon does, checking at every look that the two
/// never hold at once; how long it took.
async fn until(
    netd: Option<&Resolver>,
    daemon: &Resolver,
    within: Duration,
    netd_holds: bool,
) -> Duration {
    let t = Instant::now();
    loop {
        let n = netd.is_some_and(Resolver::holding);
        let d = daemon.holding();
        assert!(!(n && d), "both hold the socket");
        if n == netd_holds && d != netd_holds {
            return t.elapsed();
        }
        assert!(
            t.elapsed() < within,
            "not settled within {within:?} (netd {n}, daemon {d})"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Asks the socket every few milliseconds: the longest stretch with no answer, and how many asks went unanswered.
struct Probe {
    stop: Arc<AtomicBool>,
    task: JoinHandle<(Duration, u32)>,
}

async fn answers(dns: SocketAddr) -> bool {
    let s = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    if s.connect(dns).await.is_err() || s.send(&query("web.shop.doze", TYPE_A)).await.is_err() {
        return false;
    }
    let mut buf = [0u8; 512];
    matches!(
        tokio::time::timeout(Duration::from_millis(100), s.recv(&mut buf)).await,
        Ok(Ok(_))
    )
}

impl Probe {
    fn start(p: &Place) -> Probe {
        let (stop, dns) = (Arc::new(AtomicBool::new(false)), p.dns);
        let flag = Arc::clone(&stop);
        let task = tokio::spawn(async move {
            let (mut last, mut longest, mut missed) = (Instant::now(), Duration::ZERO, 0);
            while !flag.load(Ordering::Relaxed) {
                if answers(dns).await {
                    longest = longest.max(last.elapsed());
                    last = Instant::now();
                } else {
                    missed += 1;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            (longest.max(last.elapsed()), missed)
        });
        Probe { stop, task }
    }

    async fn end(self) -> (Duration, u32) {
        self.stop.store(true, Ordering::Relaxed);
        self.task.await.unwrap()
    }
}

async fn netd_up(p: &Place) -> Netd {
    let netd = Netd::start(p);
    let t = Instant::now();
    while !netd.peer.holding() {
        assert!(
            t.elapsed() < Duration::from_secs(3),
            "the network daemon never bound"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    netd
}

/// Each row, twice over on one home and address.
macro_rules! row {
    ($name:ident, $body:ident) => {
        row!($name, $body, true);
    };
    ($name:ident, $body:ident, $when:expr) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $name() {
            if !$when {
                return;
            }
            let p = Place::new();
            for _ in 0..2 {
                $body(&p).await;
            }
        }
    };
}

async fn netd_alive_daemon_starts(p: &Place) {
    let netd = netd_up(p).await;
    let d = p.daemon();
    p.poke();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        netd.peer.holding() && !d.holding(),
        "the daemon took it from the network daemon"
    );
    d.close().await;
    netd.term().await;
}
row!(
    netd_alive_a_daemon_that_starts_stands_back,
    netd_alive_daemon_starts
);

async fn netd_dead_daemon_starts(p: &Place) {
    for stale in [false, true] {
        if stale {
            // A daemon killed with -9 left its record behind.
            Netd::start(p).kill9().await;
        }
        let d = p.daemon();
        until(None, &d, Duration::from_secs(2), false).await;
        d.close().await;
        let _ = std::fs::remove_file(p.file());
    }
}
row!(netd_dead_a_daemon_holds, netd_dead_daemon_starts);

async fn daemon_holds_netd_starts(p: &Place) {
    let d = p.daemon();
    until(None, &d, Duration::from_secs(2), false).await;
    let probe = Probe::start(p);
    let netd = Netd::start(p);
    let took = until(Some(&netd.peer), &d, WINDOW, true).await;
    let (dark, _) = probe.end().await;
    assert!(
        dark <= WINDOW,
        "dark for {dark:?} during the handback (took {took:?})"
    );
    d.close().await;
    netd.term().await;
}
// Without folder events (Linux) the handback is the serving daemon's slow timer: `handback_on_the_timer_alone`.
row!(
    a_daemon_holding_hands_back_when_netd_starts,
    daemon_holds_netd_starts,
    Watch::notifies()
);

async fn netd_stops(p: &Place) {
    let netd = netd_up(p).await;
    let d = p.daemon();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let probe = Probe::start(p);
    netd.term().await;
    let took = until(None, &d, takeover_limit(), false).await;
    let (dark, _) = probe.end().await;
    assert!(
        dark <= takeover_limit(),
        "dark for {dark:?} after the network daemon stopped (took over in {took:?})"
    );
    d.close().await;
}
row!(netd_stops_the_daemon_takes_over, netd_stops);

async fn netd_restarts(p: &Place, killed: bool) {
    let netd = netd_up(p).await;
    let d = p.daemon();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let probe = Probe::start(p);
    if killed {
        netd.kill9().await;
    } else {
        netd.term().await;
    }
    let again = Netd::start(p);
    until(Some(&again.peer), &d, WINDOW, true).await;
    let (dark, _) = probe.end().await;
    assert!(dark <= WINDOW, "dark for {dark:?} across the restart");
    d.close().await;
    again.term().await;
}

async fn netd_restarts_both_ways(p: &Place) {
    // Stopped and started again at once (setup, kick-netd), and killed with -9 then started by launchd: either way the
    // new daemon ends with the socket.
    netd_restarts(p, false).await;
    netd_restarts(p, true).await;
}
// Without folder events a daemon that took the socket between is handed back only at its slow timer.
row!(
    netd_restarting_part_way_ends_holding,
    netd_restarts_both_ways,
    Watch::notifies()
);

async fn daemon_killed(p: &Place) {
    let netd = netd_up(p).await;
    let d = p.daemon();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let probe = Probe::start(p);
    tokio::time::sleep(Duration::from_millis(100)).await;
    d.kill().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (_, missed) = probe.end().await;
    assert_eq!(
        missed, 0,
        "a question went unanswered when a stack's daemon was killed"
    );
    assert!(netd.peer.holding());
    netd.term().await;
}
row!(a_daemon_killed_with_9_leaves_no_dark_window, daemon_killed);

async fn netd_gone_for_good(p: &Place) {
    let netd = netd_up(p).await;
    let d = p.daemon();
    tokio::time::sleep(Duration::from_millis(100)).await;
    netd.kill9().await;
    // Nothing was written; the next change in the folder (any program's) is when the daemon looks, and the dead pid
    // does not hold it back. (With nothing written at all, `standby::STANDBY`.)
    p.poke();
    until(None, &d, takeover_limit(), false).await;
    d.close().await;
    let _ = std::fs::remove_file(p.file());
}
row!(
    a_daemon_never_stands_back_for_a_dead_netd,
    netd_gone_for_good
);

async fn netd_alive_not_serving(p: &Place) {
    // The daemon's process lives (its packet loop) but its resolver is gone: nothing holds the socket.
    let process = FakeProcess::start();
    record(&p.file(), process.pid(), &p.dns.to_string(), None);
    age(&p.file(), FRESH * 2);
    let d = p.daemon();
    until(None, &d, Duration::from_secs(2), false).await;
    // It is not stood back for again, whatever wakes the program.
    p.poke();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(d.holding(), "handed back to a daemon that does not answer");
    // A daemon started since is another: it gets the socket.
    let netd = Netd::start(p);
    if Watch::notifies() {
        until(Some(&netd.peer), &d, WINDOW, true).await;
    }
    d.close().await;
    netd.term().await;
    drop(process);
}
row!(
    netd_alive_but_not_answering_the_daemon_serves,
    netd_alive_not_serving
);

async fn not_netd(p: &Place) {
    let stranger = FakeProcess::start();
    let dns = p.dns.to_string();
    // A live process that is not the one the record names (it started at another time), and a daemon for another
    // address: neither holds a program back.
    for (start, addr) in [(Some(1), dns.as_str()), (None, "127.0.0.1:9")] {
        record(&p.file(), stranger.pid(), addr, start);
        let d = p.daemon();
        until(None, &d, Duration::from_secs(2), false).await;
        d.close().await;
    }
    let _ = std::fs::remove_file(p.file());
}
row!(a_record_that_is_not_netd_holds_nobody_back, not_netd);

/// Linux: nothing is watched, so a serving daemon learns the network daemon is back on its slow timer alone. On a clock
/// that only moves when everything waits, the handback comes at the first timer after the daemon's record appears.
#[tokio::test(start_paused = true)]
async fn handback_on_the_timer_alone() {
    let p = Place::new();
    let prefer = p.prefer();
    let mut standby = crate::standby::Standby::new(None);
    let t = tokio::time::Instant::now();
    let early = tokio::time::timeout(
        Duration::from_secs(95),
        resolver::handback(Some(&prefer), &mut standby),
    )
    .await;
    assert!(early.is_err(), "handed back with no daemon");
    let netd = FakeProcess::start();
    record(&p.file(), netd.pid(), &p.dns.to_string(), None);
    resolver::handback(Some(&prefer), &mut standby).await;
    // The first wait gave up at 95 s; the next timer after it is 30 s on.
    assert_eq!(
        t.elapsed(),
        Duration::from_secs(95) + crate::standby::YIELDED
    );
}

#[path = "prefer_weight_tests.rs"]
mod weight;
