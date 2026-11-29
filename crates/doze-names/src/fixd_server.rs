//! fixd's process (macOS): the socket launchd hands over, one request per connection, the real machine as root.

pub(super) use imp::run;

#[cfg(target_os = "macos")]
mod imp {
    use super::super::{Config, IDLE, Keep, LOG, MAX_REQUEST, Machine, SOCKET_NAME, STATE, handle};
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::time::{Duration, Instant, SystemTime};

    /// The real machine, as root.
    struct Root;

    impl Machine for Root {
        fn run(&self, program: &str, args: &[&str]) -> Result<(), String> {
            let out = std::process::Command::new(program)
                .args(args)
                .env_clear()
                .stdin(std::process::Stdio::null())
                .output()
                .map_err(|e| format!("{program}: {e}"))?;
            if out.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "{program} {}: {} {}",
                    args.join(" "),
                    out.status,
                    String::from_utf8_lossy(&out.stderr).trim()
                ))
            }
        }

        fn read(&self, path: &Path) -> Option<String> {
            std::fs::read_to_string(path).ok()
        }

        fn write_whole(&self, path: &Path, tmp: &Path, text: &str) -> Result<(), String> {
            use std::os::unix::fs::PermissionsExt;
            let err = |e: std::io::Error| format!("{}: {e}", path.display());
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(err)?;
            }
            let _ = std::fs::remove_file(tmp);
            std::fs::write(tmp, text).map_err(err)?;
            std::fs::set_permissions(tmp, std::fs::Permissions::from_mode(0o644)).map_err(err)?;
            std::fs::rename(tmp, path).map_err(err)
        }
    }

    struct Files;

    impl Keep for Files {
        fn load(&self) -> String {
            std::fs::read_to_string(STATE).unwrap_or_default()
        }

        fn save(&self, text: &str) {
            let tmp = format!("{STATE}.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, STATE);
            }
        }

        fn log(&self, line: &str) {
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(LOG)
            {
                let _ = f.write_all(line.as_bytes());
            }
        }
    }

    pub(in crate::fixd) fn run(cfg: &Config) -> u8 {
        if !doze_os::privilege::is_privileged().unwrap_or(false) {
            eprintln!("doze-fixd: runs as root, from its launchd job");
            return 2;
        }
        let listener = match doze_os::launchd::activate_socket(SOCKET_NAME) {
            Ok(mut fds) if !fds.is_empty() => UnixListener::from(fds.swap_remove(0)),
            Ok(_) => {
                eprintln!("doze-fixd: launchd handed over no socket");
                return 2;
            }
            Err(e) => {
                eprintln!("doze-fixd: no socket from launchd ({e}): it is started by its job only");
                return 2;
            }
        };
        if listener.set_nonblocking(true).is_err() {
            return 1;
        }
        let mut last = Instant::now();
        while last.elapsed() < IDLE {
            match listener.accept() {
                Ok((stream, _)) => {
                    one(stream, cfg);
                    last = Instant::now();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    eprintln!("doze-fixd: accept: {e}");
                    return 1;
                }
            }
        }
        0
    }

    /// One connection: its peer, its one line (read with a deadline), the answer.
    fn one(mut stream: UnixStream, cfg: &Config) {
        let peer = (
            doze_os::launchd::peer_uid(&stream).ok(),
            doze_os::launchd::peer_pid(&stream).ok(),
        );
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let mut line = Vec::new();
        let mut buf = [0u8; 64];
        // A peer that may not ask is answered without its request being read.
        if peer.0 == Some(cfg.uid) {
            while !line.contains(&b'\n') && line.len() <= MAX_REQUEST {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => line.extend_from_slice(buf.get(..n).unwrap_or_default()),
                }
            }
        }
        let reply = handle(&line, peer, cfg, &Root, &Files, SystemTime::now());
        let _ = stream.write_all(reply.line().as_bytes());
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub(in crate::fixd) fn run(_: &super::super::Config) -> u8 {
        eprintln!("doze-fixd: doze's repair helper is macOS's");
        2
    }
}
