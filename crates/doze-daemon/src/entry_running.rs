//! What the daemon runs beside serving (the module pool's reaper), and its stop: the engine's shutdown, in a hurry
//! when it is asked to stop a second time, and the lines it says on the way.

use crate::catalog::Catalog;
use std::sync::Arc;

/// Stops module processes nothing has called for a while: sleeps until the first could be due (the pool's idle limit
/// with none running), not on a fixed 30 s tick. The floor keeps a pass that stops nothing from repeating at once.
pub(super) async fn reap_modules(catalog: Arc<Catalog>) {
    const FLOOR: std::time::Duration = std::time::Duration::from_secs(1);
    loop {
        let wait = catalog.pool.next_reap().await.max(FLOOR);
        tokio::time::sleep(wait).await;
        catalog.pool.reap_idle().await;
    }
}

/// A line in the daemon's log (its stderr): one write, and no panic when it fails (a full disk), where `eprintln!`
/// would panic in the middle of a stop.
pub(super) fn say(line: &str) {
    use std::io::Write as _;
    let _ = std::io::stderr()
        .lock()
        .write_all(format!("{line}\n").as_bytes());
}

/// The engine's shutdown, dependants first, while the front stays open (on their way out they still reach what they
/// need through it). Another SIGTERM or SIGINT on the same handlers that saw the first (installed before the daemon
/// served, so none can fall between two installs) stops waiting for dependants: whatever is not being stopped yet is
/// stopped now in a hurry, and what is still being stopped 2 s later is killed.
pub(super) async fn shut_down(engine: &doze_engine::Engine, mut stop: doze_os::signal::Stop) {
    let shutdown = engine.shutdown();
    tokio::pin!(shutdown);
    // Biased, the shutdown first: a second request already pending when this is first polled must not hurry before
    // the shutdown has made its own first stops.
    tokio::select! {
        biased;
        () = &mut shutdown => return,
        _ = stop.next() => {}
    }
    say("doze daemon: asked to stop again: stopping everything still running now");
    engine.hurry();
    shutdown.await;
}

/// After the engine's shutdown: no instance is taken out of the run any more, and every container the engine still has
/// asleep is stopped, since no front door is left to wake it (`crate::container`'s settle table).
pub(super) async fn settle_containers(
    watching: Option<tokio::task::JoinHandle<()>>,
    containers: &[Arc<crate::container::ContainerPlanner>],
) {
    if let Some(w) = watching {
        w.abort();
    }
    crate::container::stop_all_asleep(containers).await;
}

/// The soft limit on open files the daemon asks for (at most the hard limit; macOS caps it at 10,240 anyway).
#[cfg(unix)]
const OPEN_FILES: u64 = 8192;

/// Raises the soft limit on open files, as kafka and aws do. macOS starts a program from a terminal at 256, and the
/// control socket alone may hold 128 connections and 16 being turned away, besides the daemon's logs, its pipes to each
/// process and its front door's listeners. The processes it starts inherit the raised limit. A limit that cannot be
/// raised is said, and the daemon goes on.
pub(super) fn raise_open_files() {
    #[cfg(unix)]
    if let Err(e) = rlimit::increase_nofile_limit(OPEN_FILES) {
        say(&format!(
            "doze daemon: the limit on open files could not be raised: {e}"
        ));
    }
}
