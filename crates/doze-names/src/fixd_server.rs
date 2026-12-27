//! fixd's process (macOS): the socket launchd hands over, one request per connection, the real machine as root.

pub(super) use imp::{run, turn_away};

#[cfg(target_os = "macos")]
mod imp {
    use super::super::{
        Config, Existing, Files, IDLE, LOG, Machine, Memory, SOCKET_NAME, STATE, Waited, farewell,
        handle, one_line, run::Running,
    };
    use doze_os::local::LocalStream;
    use std::cell::RefCell;
    use std::io::Write;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::time::{Duration, Instant, SystemTime};

    /// The real machine, as root, and the programs it left running at their bound (`launchctl kickstart` inside
    /// netd's throttle), reaped on each turn of the loop.
    #[derive(Default)]
    struct Root {
        running: RefCell<Running>,
    }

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

        fn run_within(&self, program: &str, args: &[&str], bound: Duration) -> Waited {
            self.running.borrow_mut().run_within(program, args, bound)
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

    /// Closes every connection waiting on launchd's socket, for a start that cannot serve. launchd starts the job again
    /// for as long as one waits, so an exit that leaves it there is a start a second without end (seen on a Mac,
    /// 2026-12-24). The asker reads the end of the stream, as for any fixd that went away.
    pub(in crate::fixd) fn turn_away() {
        for fd in doze_os::launchd::activate_socket(SOCKET_NAME).unwrap_or_default() {
            super::close_waiting(&UnixListener::from(fd));
        }
    }

    pub(in crate::fixd) fn run(cfg: &Config) -> u8 {
        if !doze_os::privilege::is_privileged().unwrap_or(false) {
            doze_os::log_line::line(format_args!(
                "doze-fixd: runs as root, from its launchd job"
            ));
            turn_away();
            return 2;
        }
        let listener = match doze_os::launchd::activate_socket(SOCKET_NAME) {
            Ok(mut fds) if !fds.is_empty() => UnixListener::from(fds.swap_remove(0)),
            Ok(_) => {
                doze_os::log_line::line(format_args!("doze-fixd: launchd handed over no socket"));
                return 2;
            }
            Err(e) => {
                doze_os::log_line::line(format_args!(
                    "doze-fixd: no socket from launchd ({e}): it is started by its job only"
                ));
                return 2;
            }
        };
        if listener.set_nonblocking(true).is_err() {
            return 1;
        }
        let (keep, mut mem, root) = (files(), Memory::default(), Root::default());
        let mut last = Instant::now();
        // Not idle while a program it ran is still running: fixd's exit would end it with the job, unreaped.
        while last.elapsed() < IDLE || root.running.borrow().waiting() > 0 {
            root.running.borrow_mut().reap();
            match listener.accept() {
                Ok((stream, _)) => {
                    one(stream, cfg, (&root, &keep), &mut mem);
                    last = Instant::now();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    doze_os::log_line::line(format_args!("doze-fixd: accept: {e}"));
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
    fn one(stream: UnixStream, cfg: &Config, (root, keep): (&Root, &Files), mem: &mut Memory) {
        let peer = (
            doze_os::launchd::peer_uid(&stream).ok(),
            doze_os::launchd::peer_pid(&stream).ok(),
        );
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_write_timeout(Some(READ_DEADLINE));
        let mut stream = LocalStream::from(stream);
        // A peer that may not ask is answered without its request being read.
        let line = if peer.0 == Some(cfg.uid) {
            super::read_request(&stream, Instant::now() + READ_DEADLINE)
        } else {
            Vec::new()
        };
        let reply = handle(&line, peer, cfg, (root, keep), mem, SystemTime::now());
        let _ = stream.write_all(reply.line().as_bytes());
    }
}

/// Accepts and closes what waits on `listener`, and returns when nothing does.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn close_waiting(listener: &std::os::unix::net::UnixListener) {
    if listener.set_nonblocking(true).is_err() {
        return;
    }
    while listener.accept().is_ok() {}
}

/// One request line from a connection: read until its newline, past [`MAX_REQUEST`](super::MAX_REQUEST), the end
/// of the stream, or `deadline` (one deadline for the whole line, not one per read).
///
/// A peer that wrote its line and closed before fixd read it (`/usr/bin/nc -U` while launchd was still starting fixd)
/// is read all the same: its bytes are in the socket. macOS refuses socket options on a socket whose peer has closed
/// (`setsockopt` gives `EINVAL` once it can neither send nor receive more), so `set_read_timeout` fails there; fixd
/// used to stop reading at that and answer "malformed" to a request it never read (the owner's Mac, 2026-11-29, logged
/// with `pid=?`: the gone peer's pid cannot be asked for either). So no option is set: the read itself has the limit.
// fixd serves on macOS only (Linux's helper comes later); the tests run it on every Unix, so it is built for those two.
#[cfg(any(target_os = "macos", all(test, unix)))]
pub(super) fn read_request(
    stream: &doze_os::local::LocalStream,
    deadline: std::time::Instant,
) -> Vec<u8> {
    let mut line = Vec::new();
    let mut buf = [0u8; 64];
    while !line.contains(&b'\n') && line.len() <= super::MAX_REQUEST {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break;
        }
        match stream.read_within(&mut buf, Some(left)) {
            Ok(0) | Err(_) => break,
            Ok(n) => line.extend_from_slice(buf.get(..n).unwrap_or_default()),
        }
    }
    line
}

#[cfg(not(target_os = "macos"))]
mod imp {
    /// launchd holds a socket for fixd on macOS only.
    pub(in crate::fixd) fn turn_away() {}

    pub(in crate::fixd) fn run(_: &super::super::Config) -> u8 {
        doze_os::log_line::line(format_args!("doze-fixd: doze's repair helper is macOS's"));
        2
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)] // WHY: test setup
mod tests {
    use super::{close_waiting, read_request};
    use doze_os::local::LocalStream;
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::time::{Duration, Instant};

    fn listener(tag: &str) -> (UnixListener, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("dzfr-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("s");
        (UnixListener::bind(&sock).unwrap(), dir)
    }

    /// What `/usr/bin/nc -U` did on the owner's Mac when fixd was started by its first connection: the line written
    /// and the connection closed before fixd accepted it. The line is still there to read, and must be read.
    #[test]
    fn a_line_written_and_closed_before_the_accept_is_read() {
        let (l, dir) = listener("closed");
        let mut c = UnixStream::connect(dir.join("s")).unwrap();
        c.write_all(b"{\"verb\":\"reload\"}\n").unwrap();
        drop(c);
        let s = LocalStream::from(l.accept().unwrap().0);
        let got = read_request(&s, Instant::now() + Duration::from_secs(2));
        assert_eq!(
            got,
            b"{\"verb\":\"reload\"}\n",
            "{:?}",
            String::from_utf8_lossy(&got)
        );
        // Why it used to be lost, and why the log said pid=?: on macOS a socket whose peer has closed may refuse
        // socket options (EINVAL) and the peer's pid, depending on whether the close has reached the kernel by the
        // accept, so neither is asserted (CI saw the options accepted once in 40 runs). What the gate relies on is
        // asserted: the uid, kept from the connect, is known either way.
        #[cfg(target_os = "macos")]
        {
            let mut c2 = UnixStream::connect(dir.join("s")).unwrap();
            c2.write_all(b"x").unwrap();
            drop(c2);
            let (s2, _) = l.accept().unwrap();
            assert!(doze_os::launchd::peer_uid(&s2).is_ok());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A start that cannot serve leaves nothing waiting (launchd would start it again for it), and each asker reads the
    /// end at once instead of waiting its time out.
    #[test]
    fn a_start_that_cannot_serve_closes_every_waiting_connection() {
        let (l, dir) = listener("away");
        let mut waiting: Vec<_> = (0..3)
            .map(|_| UnixStream::connect(dir.join("s")).unwrap())
            .collect();
        // Before the close: macOS refuses socket options once the peer has closed.
        for c in &waiting {
            c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        }
        close_waiting(&l);
        assert_eq!(
            l.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        for c in &mut waiting {
            assert_eq!(c.read(&mut [0u8; 8]).unwrap(), 0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A connection that sends nothing and closes: an empty request (malformed), at once, not after the deadline.
    #[test]
    fn a_connection_that_sends_nothing_reads_empty_at_once() {
        let (l, dir) = listener("empty");
        drop(UnixStream::connect(dir.join("s")).unwrap());
        let s = LocalStream::from(l.accept().unwrap().0);
        let start = Instant::now();
        assert!(read_request(&s, Instant::now() + Duration::from_secs(2)).is_empty());
        assert!(start.elapsed() < Duration::from_secs(1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The rest of a line, or its end, is not waited for in a read, where macOS can lose the end: a socket set not to block
    /// fails a plain read that finds nothing.
    #[test]
    fn a_line_in_two_halves_is_waited_for_but_never_in_the_read() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        let writer = std::thread::spawn(move || {
            theirs.write_all(b"{\"verb\":").unwrap();
            std::thread::sleep(Duration::from_millis(50));
            theirs.write_all(b"\"reload\"}").unwrap();
            std::thread::sleep(Duration::from_millis(50));
            theirs.shutdown(std::net::Shutdown::Write).unwrap();
            theirs
        });
        let ours = LocalStream::from(ours);
        let got = read_request(&ours, Instant::now() + Duration::from_secs(20));
        assert_eq!(got, b"{\"verb\":\"reload\"}");
        drop(writer.join().unwrap());
    }

    /// A peer that sends half a line and stays: the whole read ends at the one deadline.
    #[test]
    fn a_half_line_ends_at_the_deadline() {
        let (l, dir) = listener("half");
        let mut c = UnixStream::connect(dir.join("s")).unwrap();
        c.write_all(b"{\"verb\"").unwrap();
        let s = LocalStream::from(l.accept().unwrap().0);
        let start = Instant::now();
        let got = read_request(&s, Instant::now() + Duration::from_millis(300));
        assert_eq!(got, b"{\"verb\"");
        assert!(
            start.elapsed() >= Duration::from_millis(250)
                && start.elapsed() < Duration::from_secs(2)
        );
        drop(c);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
