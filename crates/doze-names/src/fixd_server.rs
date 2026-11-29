//! fixd's process (macOS): the socket launchd hands over, one request per connection, the real machine as root.

pub(super) use imp::run;

#[cfg(target_os = "macos")]
mod imp {
    use super::super::{
        Config, Existing, Files, IDLE, LOG, MAX_REQUEST, Machine, Memory, SOCKET_NAME, STATE,
        farewell, handle, one_line,
    };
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
                    one_line(String::from_utf8_lossy(&out.stderr).trim())
                ))
            }
        }

        fn run_input(&self, program: &str, args: &[&str], input: &str) -> Result<(), String> {
            use std::io::Write as _;
            let mut child = std::process::Command::new(program)
                .args(args)
                .env_clear()
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| format!("{program}: {e}"))?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin
                    .write_all(input.as_bytes())
                    .map_err(|e| format!("{program}: {e}"))?;
            }
            let out = child
                .wait_with_output()
                .map_err(|e| format!("{program}: {e}"))?;
            if out.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "{program}: {} {}",
                    out.status,
                    one_line(String::from_utf8_lossy(&out.stderr).trim())
                ))
            }
        }

        fn read(&self, path: &Path) -> Existing {
            match std::fs::read(path) {
                Ok(bytes) => String::from_utf8(bytes).map_or(Existing::Unreadable, Existing::Text),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Existing::Absent,
                Err(_) => Existing::Unreadable,
            }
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

    fn files() -> Files {
        Files {
            state: STATE.into(),
            log: LOG.into(),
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
        let (keep, mut mem) = (files(), Memory::default());
        let mut last = Instant::now();
        while last.elapsed() < IDLE {
            match listener.accept() {
                Ok((stream, _)) => {
                    one(stream, cfg, &keep, &mut mem);
                    last = Instant::now();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    eprintln!("doze-fixd: accept: {e}");
                    farewell(&mut mem, &keep, SystemTime::now());
                    return 1;
                }
            }
        }
        farewell(&mut mem, &keep, SystemTime::now());
        0
    }

    /// How long a connection has to send its line, all of it: one deadline, not one per read.
    const READ_DEADLINE: Duration = Duration::from_secs(2);

    /// One connection: its peer, its one line (read within [`READ_DEADLINE`] in all), the answer.
    fn one(mut stream: UnixStream, cfg: &Config, keep: &Files, mem: &mut Memory) {
        let peer = (
            doze_os::launchd::peer_uid(&stream).ok(),
            doze_os::launchd::peer_pid(&stream).ok(),
        );
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_write_timeout(Some(READ_DEADLINE));
        let deadline = Instant::now() + READ_DEADLINE;
        let mut line = Vec::new();
        let mut buf = [0u8; 64];
        // A peer that may not ask is answered without its request being read.
        if peer.0 == Some(cfg.uid) {
            while !line.contains(&b'\n') && line.len() <= MAX_REQUEST {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
                    break;
                }
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => line.extend_from_slice(buf.get(..n).unwrap_or_default()),
                }
            }
        }
        let reply = handle(&line, peer, cfg, (&Root, keep), mem, SystemTime::now());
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
