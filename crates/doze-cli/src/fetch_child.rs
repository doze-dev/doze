//! `doze __fetch` (hidden): one download for the daemon, in a process of its own, so the daemon never holds an HTTPS
//! client (`doze_fetch::child`). One request line on stdin, one reply line on stdout, and a download said on stderr
//! (the daemon's log) as it starts.

use crate::ctx::VERSION;
use crate::registry;
use doze_fetch::child::{self, Place};
use doze_fetch::modules::Modules;
use std::io::Write;
use std::path::Path;

/// The argument that runs it.
pub const ARG: &str = "__fetch";

/// Serves one request from stdin; the exit code (0 even when the download failed: the reply says why).
pub fn serve(home: &Path, registry: registry::Config) -> u8 {
    serve_then(home, registry, |_| {})
}

/// As [`serve`], then, once the reply is out, `document` is called with a module whose documentation this machine lacks
/// for the release it now runs (`lint` reads it). The real program starts a detached `__refresh` there; a program that
/// only answers `__daemon` and `__fetch` has nothing to start.
pub fn serve_then(home: &Path, mut registry: registry::Config, document: impl FnOnce(&str)) -> u8 {
    // The daemon's log, whose lines `doze up` shows while it waits.
    registry.waiting = |said| {
        let _ = writeln!(std::io::stderr(), "doze: {said}");
        // And the daemon itself, which waits for the reply, that this one is at work.
        let _ = writeln!(std::io::stdout());
    };
    let place = Place {
        modules: Modules {
            registry,
            home: home.into(),
            triple: crate::platform::triple(),
            protocol: i64::from(doze_module_proto::version::CURRENT.major),
            doze: VERSION.into(),
        },
        // A daemon started for a dry run says so in its environment: nothing it fetches is pinned in doze.lock.
        lock_writes: std::env::var_os(doze_fetch::child::READ_ONLY_LOCK).is_none(),
    };
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    // Neither is locked: `waiting` writes to them from a thread of its own while this one waits.
    let mut out = std::io::stdout();
    let mut log = std::io::stderr();
    match child::run(&mut input, &mut out, &mut log, &place) {
        Ok(reply) => {
            if !reply.undocumented.is_empty() {
                document(&reply.undocumented);
            }
            0
        }
        Err(_) => 1,
    }
}
