//! When kvrocks is ready: when it has finished starting, not when its socket first accepts. kvrocks listens in its
//! constructor and serves on its first worker before `Server::Start` has started the rest, and a stop in that window
//! is lost upstream (2.16.0): the signal handler logs and locks while the main thread may hold the logger, a worker
//! whose event loop has not yet run clears the loop-break it was sent, and the task runner refuses to start once asked
//! to stop. That kvrocks never exits and is killed at the end of its grace (CI, 2026-12-08 and 2026-12-11). So doze
//! counts it ready only once `INFO` says both:
//! - `used_memory_startup` is set: `Start` stores it after every thread is made, just before "Ready to accept
//!   connections";
//! - every entry of `worker_cpu_time` (2.16 and later) is above zero: each worker thread has run, so it reaches its
//!   event loop before any stop can.
//!
//! A kvrocks too old to report a field is not held to it (2.5 added the first, 2.16 the second).
//!
//! It runs as the module's own program (`<module> __ready <address> <kvrocks.conf>`), the plan's readiness command:
//! the engine stays generic, and the password is read from the config file only the user can read, never on a
//! command line `ps` shows.

use doze_resp::{Client, parse_info};
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

/// The argument that makes the module binary the readiness check.
pub(crate) const ARG: &str = "__ready";

/// The readiness command's argv for a server at `addr` (`unix:<path>` or `tcp:<host:port>`) reading `conf`.
pub(crate) fn argv(exe: &Path, addr: &str, conf: &Path) -> Vec<String> {
    vec![
        exe.to_string_lossy().into_owned(),
        ARG.into(),
        addr.into(),
        conf.to_string_lossy().into_owned(),
    ]
}

/// The readiness command's main: exit 0 once the server has finished starting, 1 (with why on stderr) otherwise.
pub(crate) fn main(args: &[OsString]) -> ExitCode {
    let (Some(addr), Some(conf)) = (args.first(), args.get(1)) else {
        return fail("usage: __ready <unix:path|tcp:host:port> <kvrocks.conf>");
    };
    let password = match std::fs::read_to_string(conf) {
        Ok(text) => password_of(&text),
        Err(e) => return fail(&format!("reading the config file: {e}")),
    };
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => return fail(&format!("cannot start: {e}")),
    };
    let addr = addr.to_string_lossy();
    match rt.block_on(info(&addr, password.as_deref())) {
        Ok(text) if started(&text) => ExitCode::SUCCESS,
        Ok(_) => fail("still starting"),
        Err(e) => fail(&e),
    }
}

fn fail(why: &str) -> ExitCode {
    #[allow(clippy::print_stderr)]
    // the engine keeps a readiness command's words for a start that never gets ready
    {
        eprintln!("kvrocks readiness: {why}");
    }
    ExitCode::FAILURE
}

/// `INFO memory cpu` from the server (the engine bounds the whole command's time).
async fn info(addr: &str, password: Option<&str>) -> Result<String, String> {
    let stream = match addr.split_once(':') {
        Some(("unix", p)) => doze_os::net::connect_unix(p).await,
        Some(("tcp", a)) => doze_os::net::connect_tcp(a).await,
        _ => return Err(format!("not an address: {addr}")),
    }
    .map_err(|e| format!("not answering: {e}"))?;
    let mut c = Client::authenticated(stream, password)
        .await
        .map_err(|e| format!("authenticating: {e}"))?;
    c.text(&["INFO", "memory", "cpu"])
        .await
        .map_err(|e| format!("INFO: {e}"))
}

/// Whether `INFO memory cpu` says kvrocks has finished starting (see the module's notes above).
fn started(info: &str) -> bool {
    let info = parse_info(info);
    let set = |v: &str| v.trim().parse::<f64>().is_ok_and(|n| n > 0.0);
    let startup = info.get("used_memory_startup").is_none_or(|v| set(v));
    let workers = info.get("worker_cpu_time").is_none_or(|v| {
        let list = v.trim().trim_start_matches('[').trim_end_matches(']');
        !list.is_empty() && list.split(',').all(set)
    });
    startup && workers
}

/// The password in kvrocks.conf as [`crate::conf::render`] writes it: `requirepass <password>`, the rest of its line.
fn password_of(conf: &str) -> Option<String> {
    conf.lines()
        .find_map(|l| l.strip_prefix("requirepass "))
        .map(str::to_string)
        .filter(|p| !p.is_empty())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const STARTING: &str = "# Memory\r\nused_memory_rss:9\r\nused_memory_startup:0\r\n\r\n# CPU\r\n\
                            used_cpu_sys:0.01\r\nworker_cpu_time:[0.000100,0.000000]\r\n";

    #[test]
    fn ready_only_once_start_is_done_and_every_worker_has_run() {
        assert!(!started(STARTING), "start not done, a worker never ran");
        let done = STARTING.replace("used_memory_startup:0", "used_memory_startup:7340032");
        assert!(!started(&done), "a worker has not run yet");
        let all = done.replace("0.000000]", "0.000012]");
        assert!(started(&all));
        let workers_ran_first = STARTING.replace("0.000000]", "0.000012]");
        assert!(!started(&workers_ran_first), "start not done");
        assert!(!started(&all.replace("[0.000100,0.000012]", "[]")));
    }

    #[test]
    fn a_field_an_older_kvrocks_lacks_holds_nothing_back() {
        // Before 2.16: no worker_cpu_time. Before 2.5: no used_memory_startup either.
        assert!(started("# Memory\r\nused_memory_startup:7340032\r\n"));
        assert!(!started("# Memory\r\nused_memory_startup:0\r\n"));
        assert!(started("# Memory\r\nused_memory_rss:9\r\n"));
    }

    #[test]
    fn the_password_comes_back_out_of_the_config_file() {
        let spec = crate::KvrocksSpec {
            workers: None,
            password: Some("p@ss w:/rd".into()),
            settings: std::collections::BTreeMap::new(),
            namespace: vec![],
        };
        let backend = doze_module::proto::msg::instance::Address::Unix("/s/k.sock".into());
        let (text, _) = crate::conf::render("/d", &backend, &spec).unwrap();
        assert_eq!(password_of(&text).as_deref(), Some("p@ss w:/rd"));
        assert_eq!(password_of("dir /d\nbind\n"), None);
    }

    #[test]
    fn the_password_is_never_on_the_command_line() {
        let v = argv(
            Path::new("/m/doze-module-kvrocks"),
            "unix:/s/kvrocks.sock",
            Path::new("/d/kvrocks.conf"),
        );
        assert_eq!(
            v,
            [
                "/m/doze-module-kvrocks",
                ARG,
                "unix:/s/kvrocks.sock",
                "/d/kvrocks.conf"
            ]
        );
    }
}
