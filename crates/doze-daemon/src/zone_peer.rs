//! The zone's resolver and front door held by a program that runs no stack: the desktop app. With no stack up,
//! nothing else served `http://web.containers.doze` without its port (the containers engine claims names but has no
//! async runtime to serve them, decision 0002 there). The app stands by as any peer does: first come holds the ports,
//! the others wait and take over when it exits; the network daemon keeps the resolver while it serves this home.
//!
//! Only where the zone is set up (the network daemon serves this home): on a machine with no setup there is nothing to
//! front port-less. Idle cost: one thread with a single-threaded runtime, parked; the standing-by retries are the same
//! as a stack daemon's.

use std::path::Path;

/// Serves the zone of `home` from a thread of its own while the program runs; `false` when names are not set up here
/// (nothing is started) or the thread could not be made.
#[allow(clippy::print_stderr)] // WHY: the zone's lines go to the program's log, as a stack daemon's do
pub fn stand_by(home: &Path, owner: &'static str) -> bool {
    let reg = doze_names::Registry::open(home, owner);
    if !doze_names::zone_usable(home, reg.net()) {
        return false;
    }
    let home = home.to_path_buf();
    std::thread::Builder::new()
        .name("doze-zone".into())
        .stack_size(512 * 1024)
        .spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            rt.block_on(async move {
                let log: doze_names::resolver::Log =
                    std::sync::Arc::new(|line| eprintln!("{line}"));
                let mut rc = doze_names::resolver::ResolverConfig::from_registry(&reg);
                rc.log = log.clone();
                let addr = rc.addr.clone();
                rc.prefer = Some(std::sync::Arc::new(doze_names::prefer::Prefer::for_home(
                    &home, &addr,
                )));
                let _resolver = doze_names::resolver::serve(rc);
                let mut fc = doze_names::front_door::FrontConfig::for_zone(
                    &reg,
                    &doze_names::ca::ca_dir(&home),
                );
                fc.log = log;
                let _door = doze_names::front_door::serve(fc);
                std::future::pending::<()>().await;
            });
        })
        .is_ok()
}
