//! Where the engine keeps things, under Doze's home on macOS.
//! The engine's daemon takes these as its defaults when it is given the home, and the CLI computes the same paths
//! to find it, so both use this one function.
//!
//! ```text
//! <home>/containers/data             DATA: the store, the layers, the state, the VM's data disk (APFS on macOS)
//! <home>/containers/run              RUN: sockets and locks, if RUN/engine.sock fits a Unix socket's path,
//! <tmp>/doze-containers-<16 hex>     else this, named by a hash of the home (FNV-1a, stable across builds)
//! <home>/containers/logs/engine.log  the daemon's own log (with engine.log.1 before it)
//! ```
//!
//! A Linux engine is a root system service and keeps the system's paths ([`SYSTEM_DATA`], [`SYSTEM_RUN`]).

use std::path::{Path, PathBuf};

/// The control socket's name in a run directory (the Docker socket is a second name for it).
pub const CONTROL_SOCKET: &str = "engine.sock";
/// The Docker Engine API's socket in a run directory.
pub const DOCKER_SOCKET: &str = "docker.sock";
/// The lock the engine's daemon holds in a run directory for as long as it lives ([`crate::daemon_runs`]).
pub const DAEMON_LOCK: &str = "daemon.lock";
/// The lock that the process of the engine's virtual machine holds in a run directory, on macOS ([`crate::machine_runs`]).
pub const MACHINE_LOCK: &str = "vmm.lock";
/// The longest path a Unix socket may have on macOS (`sun_path` is 104 bytes with its terminating zero).
pub const MAX_SOCKET_PATH: usize = 103;
/// A Linux engine's data directory.
pub const SYSTEM_DATA: &str = "/var/lib/doze-containers";
/// A Linux engine's run directory.
pub const SYSTEM_RUN: &str = "/run/doze-containers";

/// The engine's directories under one home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirs {
    /// DATA.
    pub data: PathBuf,
    /// RUN.
    pub run: PathBuf,
    /// The daemon's own log.
    pub log: PathBuf,
    /// RUN is the fallback under `tmp`, because `<home>/containers/run/engine.sock` was too long a path.
    pub run_fell_back: bool,
}

impl Dirs {
    /// The directories under `home` (Doze's home: `DOZE_HOME`, else `~/.doze`), with `tmp` (the per-user
    /// temporary directory, `std::env::temp_dir()`) for a run directory whose socket path would be too long.
    #[must_use]
    pub fn under(home: &Path, tmp: &Path) -> Self {
        let containers = home.join("containers");
        let mut run = containers.join("run");
        let fits = run.join(CONTROL_SOCKET).as_os_str().len() <= MAX_SOCKET_PATH;
        if !fits {
            run = tmp.join(format!("doze-containers-{:016x}", fnv1a(home)));
        }
        Self {
            data: containers.join("data"),
            run,
            log: containers.join("logs").join("engine.log"),
            run_fell_back: !fits,
        }
    }
}

/// FNV-1a over the path's bytes: short, stable from build to build and machine to machine (std's hasher is not
/// promised to be).
pub(crate) fn fnv1a(path: &Path) -> u64 {
    path.as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_home_keeps_its_run_directory_under_it() {
        let dirs = Dirs::under(Path::new("/Users/me/.doze"), Path::new("/tmp"));
        assert_eq!(dirs.data, Path::new("/Users/me/.doze/containers/data"));
        assert_eq!(dirs.run, Path::new("/Users/me/.doze/containers/run"));
        assert_eq!(
            dirs.log,
            Path::new("/Users/me/.doze/containers/logs/engine.log")
        );
        assert!(!dirs.run_fell_back);
    }

    #[test]
    fn a_home_whose_socket_path_is_too_long_runs_under_tmp_by_its_hash() {
        // 103 bytes is the last that fits: "/" and 75 a's, then "/containers/run/engine.sock" (27 bytes); one more
        // byte of home is 104.
        let fits = format!("/{}", "a".repeat(75));
        let dirs = Dirs::under(Path::new(&fits), Path::new("/tmp"));
        assert_eq!(dirs.run.join(CONTROL_SOCKET).as_os_str().len(), 103);
        assert!(!dirs.run_fell_back);
        let long = format!("/{}", "a".repeat(76));
        let dirs = Dirs::under(Path::new(&long), Path::new("/var/folders/x/T"));
        assert!(dirs.run_fell_back);
        assert_eq!(
            dirs.run,
            Path::new(&format!(
                "/var/folders/x/T/doze-containers-{:016x}",
                fnv1a(Path::new(&long))
            ))
        );
        // Data stays under the home: only sockets have the limit.
        assert_eq!(dirs.data, Path::new(&long).join("containers/data"));
    }

    #[test]
    fn the_hash_is_the_published_fnv1a() {
        // FNV-1a 64 test vectors: the empty string and "a".
        assert_eq!(fnv1a(Path::new("")), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(Path::new("a")), 0xaf63_dc4c_8601_ec8c);
    }
}
