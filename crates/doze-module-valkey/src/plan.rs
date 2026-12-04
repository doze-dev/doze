//! The pieces of the plan that need care: the password file valkey reads first, and where it listens.

use doze_module::proto::msg::instance::Address;
use doze_module::proto::msg::run::{Ready, StopHow};
use doze_module::{Result, help};
use std::path::Path;

/// The config file that holds the password, in the data directory.
const AUTH_FILE: &str = "doze-auth.conf";

/// With a password, the config file holding it (valkey reads a config file only as its first argument); without
/// one, nothing, and an old file is removed so a dropped password does not linger on disk.
pub(crate) fn auth_file(data: &Path, password: Option<&str>) -> Result<Vec<String>> {
    let path = data.join(AUTH_FILE);
    let Some(p) = password else {
        help::clear_stale(&path)?;
        return Ok(vec![]);
    };
    doze_os::fs::private_dir(data).map_err(help::io_error("creating", data))?;
    doze_os::fs::write_private(&path, auth_conf(p).as_bytes())
        .map_err(help::io_error("writing", &path))?;
    Ok(vec![path.to_string_lossy().into_owned()])
}

/// `requirepass "…"`, quoted the way valkey's config parser reads a quoted argument.
pub(crate) fn auth_conf(password: &str) -> String {
    let quoted = password.replace('\\', "\\\\").replace('"', "\\\"");
    format!("# Written by doze on every boot.\nrequirepass \"{quoted}\"\n")
}

/// How long the server gets to exit once asked (module protocol 2.3): a snapshot of a large cache takes seconds, and
/// the host's 8 s for an app killed larder's valkey before it had saved (2026-11-28).
pub(crate) const STOP_GRACE_MS: u32 = 30_000;

/// How doze asks it to stop: `SHUTDOWN SAVE` through this module's own program when it keeps its data
/// ([`crate::shutdown`]), SIGTERM when `save = ""` asks for no snapshot (an append-only file, when on, is still
/// flushed on SIGTERM) or the module cannot name itself.
pub(crate) fn stop(backend: &Address, data: &Path, spec: &crate::ValkeySpec) -> StopHow {
    if spec.save.as_deref() == Some("") {
        return StopHow::Terminate;
    }
    let Ok(exe) = std::env::current_exe() else {
        return StopHow::Terminate;
    };
    let addr = match backend {
        Address::Unix(p) => format!("unix:{p}"),
        Address::Tcp(a) => format!("tcp:{a}"),
    };
    let auth = spec.password().map(|_| data.join(AUTH_FILE));
    StopHow::Command(crate::shutdown::argv(&exe, &addr, auth.as_deref()))
}

/// The listening arguments and the readiness check for a granted backend.
pub(crate) fn listen(addr: Address) -> Result<(Vec<String>, Ready)> {
    match addr {
        Address::Unix(p) => Ok((
            vec![
                "--port".into(),
                "0".into(),
                "--unixsocket".into(),
                p.clone(),
            ],
            Ready::Socket(p),
        )),
        Address::Tcp(a) => {
            let (host, port) = help::host_port(&a)?;
            let args = vec!["--port".into(), port.into(), "--bind".into(), host.into()];
            Ok((args, Ready::Tcp(a.clone())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_line_survives_quotes_and_backslashes() {
        assert_eq!(
            auth_conf(r#"a"b\c d"#),
            "# Written by doze on every boot.\nrequirepass \"a\\\"b\\\\c d\"\n"
        );
    }
}
