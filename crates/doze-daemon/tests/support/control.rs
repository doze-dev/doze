//! What the control-channel tests share: a daemon on a temporary stack, and raw connections to it. Each test file uses
//! part of it.
#![allow(dead_code)]

use doze_daemon::{Daemon, Limits, StackInfo};
use doze_engine::Engine;
use doze_os::local::LocalStream;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(crate) fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("dzl-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `None` where the system has no local control socket yet (Windows).
pub(crate) fn daemon(tag: &str, limits: Limits) -> Option<(Daemon, doze_daemon::Serving, PathBuf)> {
    let dir = temp(tag);
    let e = Engine::builder("t", &dir).build().unwrap();
    let sock = dir.join("run/doze.admin.sock");
    let d = Daemon::at(e, BTreeMap::new(), StackInfo::default(), sock.clone()).with_limits(limits);
    match d.serve() {
        Err(err) if err.kind() == std::io::ErrorKind::Unsupported => {
            eprintln!("skipped: {err}");
            None
        }
        s => Some((d, s.unwrap(), sock)),
    }
}

/// A raw connection: lines in, frames out.
pub(crate) struct Raw {
    pub(crate) w: LocalStream,
    pub(crate) r: BufReader<LocalStream>,
}

/// Connects to `sock`, waiting while its listen backlog is full (macOS refuses a connection past it: 128 at once, and
/// a loaded runner accepts late). Up to 30 s: room for a loaded runner; a daemon that has stopped accepting fails here.
pub(crate) fn connect(sock: &Path) -> LocalStream {
    let from = Instant::now();
    loop {
        match LocalStream::connect(sock) {
            Err(e)
                if e.kind() == std::io::ErrorKind::ConnectionRefused
                    && from.elapsed() < Duration::from_secs(30) =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            c => return c.unwrap(),
        }
    }
}

impl Raw {
    pub(crate) fn open(sock: &Path) -> Raw {
        let w = connect(sock);
        w.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let r = BufReader::new(w.try_clone().unwrap());
        Raw { w, r }
    }
    pub(crate) fn greeted(sock: &Path) -> Raw {
        let mut c = Raw::open(sock);
        c.say(r#"{"hello":{"proto":2,"client":"test"}}"#);
        let hello = c.hear();
        assert!(hello["hello"]["proto"] == 2, "{hello}");
        c
    }
    pub(crate) fn say(&mut self, line: &str) {
        self.w.write_all(format!("{line}\n").as_bytes()).unwrap();
    }
    /// A hello to a daemon that may be turning this connection away (it may have closed it already: what it said is
    /// still there to read).
    pub(crate) fn hello(&mut self) {
        let _ = self.w.write_all(b"{\"hello\":{\"proto\":2}}\n");
    }
    pub(crate) fn hear(&mut self) -> serde_json::Value {
        self.try_hear()
            .unwrap_or_else(|| panic!("the connection ended"))
    }
    /// The next frame, or `None` at the end of the connection.
    pub(crate) fn try_hear(&mut self) -> Option<serde_json::Value> {
        let mut s = String::new();
        if self.r.read_line(&mut s).ok()? == 0 {
            return None;
        }
        Some(serde_json::from_str(s.trim_end()).unwrap_or_else(|e| panic!("{e}: {s:?}")))
    }
    /// The answer to request `id` (a stream's acknowledgement or refusal), skipping other frames.
    pub(crate) fn answer(&mut self, id: u64) -> serde_json::Value {
        loop {
            let f = self.hear();
            if f["id"] == id && f.get("response").is_some() {
                return f["response"].clone();
            }
        }
    }
    /// Whether the daemon closes the connection within `within`, reading (and dropping) what it sent first.
    pub(crate) fn closed_within(&mut self, within: Duration) -> bool {
        let until = Instant::now() + within;
        // macOS refuses the option on a socket the other side has shut down: closed.
        if self
            .r
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(200)))
            .is_err()
        {
            return true;
        }
        let mut buf = vec![0u8; 64 * 1024];
        while Instant::now() < until {
            match self.r.read(&mut buf) {
                Ok(0) => return true,
                Ok(_) => {}
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(_) => return true,
            }
        }
        false
    }
}
