use super::*;

/// A machine that records what fixd does to it and does it to a map of files.
#[derive(Default)]
struct Fake {
    ran: RefCell<Vec<String>>,
    files: RefCell<std::collections::BTreeMap<PathBuf, String>>,
    fail: Option<&'static str>,
}

impl Machine for Fake {
    fn run(&self, program: &str, args: &[&str]) -> Result<(), String> {
        self.ran
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        match self.fail {
            Some(p) if p == program => Err(format!("{program} failed")),
            _ => Ok(()),
        }
    }
    fn read(&self, path: &Path) -> Option<String> {
        self.files.borrow().get(path).cloned()
    }
    fn write_whole(&self, path: &Path, tmp: &Path, text: &str) -> Result<(), String> {
        self.ran
            .borrow_mut()
            .push(format!("write {} via {}", path.display(), tmp.display()));
        self.files
            .borrow_mut()
            .insert(path.to_path_buf(), text.to_owned());
        Ok(())
    }
}

#[derive(Default)]
struct Mem {
    state: RefCell<String>,
    log: RefCell<Vec<String>>,
}

impl Keep for Mem {
    fn load(&self) -> String {
        self.state.borrow().clone()
    }
    fn save(&self, text: &str) {
        *self.state.borrow_mut() = text.to_owned();
    }
    fn log(&self, line: &str) {
        self.log.borrow_mut().push(line.to_owned());
    }
}

const PEER: (Option<u32>, Option<i32>) = (Some(ME), Some(4242));

#[test]
fn each_verb_runs_its_fixed_commands_and_nothing_else() {
    let m = Fake::default();
    let keep = Mem::default();
    let r = handle(
        &Verb::Reload.request().into_bytes(),
        PEER,
        &cfg(),
        &m,
        &keep,
        at(0),
    );
    assert!(r.ok, "{r:?}");
    assert_eq!(
        *m.ran.borrow(),
        [
            "/usr/bin/killall -HUP mDNSResponder",
            "/usr/bin/dscacheutil -flushcache"
        ]
    );

    let m = Fake::default();
    let r = handle(
        &Verb::ZoneRoute.request().into_bytes(),
        PEER,
        &cfg(),
        &m,
        &keep,
        at(0),
    );
    assert!(r.ok, "{r:?}");
    assert_eq!(
        *m.ran.borrow(),
        [
            "write /etc/resolver/doze via /etc/.doze-resolver-doze.tmp",
            "/usr/bin/killall -HUP mDNSResponder",
            "/usr/bin/dscacheutil -flushcache"
        ]
    );
    assert_eq!(
        m.read(Path::new("/etc/resolver/doze")).unwrap(),
        "nameserver 127.0.0.1\nport 5323\n"
    );

    let m = Fake::default();
    let r = handle(
        &Verb::KickNetd.request().into_bytes(),
        PEER,
        &cfg(),
        &m,
        &keep,
        at(0),
    );
    assert!(r.ok, "{r:?}");
    assert_eq!(
        *m.ran.borrow(),
        ["/bin/launchctl kickstart system/dev.doze.netd"]
    );
    assert_eq!(r.said, Verb::KickNetd.says());
    assert_eq!(keep.log.borrow().len(), 3);
}

#[test]
fn a_zone_route_never_writes_over_someone_elses_file() {
    let m = Fake::default();
    m.files.borrow_mut().insert(
        PathBuf::from("/etc/resolver/doze"),
        "nameserver 10.1.1.1\n".into(),
    );
    let keep = Mem::default();
    let r = handle(
        &Verb::ZoneRoute.request().into_bytes(),
        PEER,
        &cfg(),
        &m,
        &keep,
        at(0),
    );
    assert_eq!(r.refused.as_deref(), Some("foreign"), "{r:?}");
    assert!(
        m.ran.borrow().is_empty(),
        "nothing written, nothing reloaded"
    );
    // doze's own, for an old port: written over.
    m.files.borrow_mut().insert(
        PathBuf::from("/etc/resolver/doze"),
        "nameserver 127.0.0.1\nport 1\n".into(),
    );
    let r = handle(
        &Verb::ZoneRoute.request().into_bytes(),
        PEER,
        &cfg(),
        &m,
        &keep,
        at(10),
    );
    assert!(r.ok, "{r:?}");
}

#[test]
fn a_refused_peer_changes_nothing_and_is_logged() {
    let m = Fake::default();
    let keep = Mem::default();
    let r = handle(
        &Verb::Reload.request().into_bytes(),
        (Some(502), Some(7)),
        &cfg(),
        &m,
        &keep,
        at(0),
    );
    assert!(!r.ok);
    assert_eq!(r.refused.as_deref(), Some("peer"));
    assert_eq!(
        r.verb, None,
        "a peer that may not ask has its request unread"
    );
    assert!(m.ran.borrow().is_empty());
    assert!(
        keep.state.borrow().is_empty(),
        "nor does it use up anyone's limit"
    );
    let log = keep.log.borrow();
    assert_eq!(log.len(), 1);
    assert!(
        log[0].starts_with("2027-01-15T08:00:00Z uid=502 pid=7 verb=? refused=peer"),
        "{log:?}"
    );
}

#[test]
fn a_failed_verb_counts_against_its_limit_and_says_why() {
    let m = Fake {
        fail: Some("/usr/bin/killall"),
        ..Fake::default()
    };
    let keep = Mem::default();
    let r = handle(
        &Verb::Reload.request().into_bytes(),
        PEER,
        &cfg(),
        &m,
        &keep,
        at(0),
    );
    assert_eq!(r.refused.as_deref(), Some("failed"), "{r:?}");
    assert!(r.said.contains("/usr/bin/killall failed"));
    // The flush is not run when the HUP failed; the next ask within 5 s is held off.
    assert_eq!(*m.ran.borrow(), ["/usr/bin/killall -HUP mDNSResponder"]);
    let r = handle(
        &Verb::Reload.request().into_bytes(),
        PEER,
        &cfg(),
        &m,
        &keep,
        at(2),
    );
    assert_eq!(r.refused.as_deref(), Some("rate"));
    assert_eq!(r.retry_ms, Some(3000));
    assert!(
        keep.log.borrow()[1].contains("verb=reload refused=rate"),
        "{:?}",
        keep.log.borrow()
    );
    // A flush that fails does not fail the reload.
    let m = Fake {
        fail: Some("/usr/bin/dscacheutil"),
        ..Fake::default()
    };
    let r = handle(
        &Verb::Reload.request().into_bytes(),
        PEER,
        &cfg(),
        &m,
        &Mem::default(),
        at(0),
    );
    assert!(r.ok, "{r:?}");
}

#[test]
fn replies_and_audit_lines_read_back() {
    let ok = Reply::of(Some(Verb::Reload), &Ok("done".into()));
    assert_eq!(
        ok.line(),
        "{\"ok\":true,\"verb\":\"reload\",\"said\":\"done\"}\n"
    );
    let rate = Reply::of(
        Some(Verb::Reload),
        &Err(Refusal::Rate(Duration::from_millis(1500))),
    );
    let back: Reply = serde_json::from_str(rate.line().trim_end()).unwrap();
    assert_eq!(back, rate);
    assert_eq!(back.retry_ms, Some(1500));
    let line = audit_line(at(0), (None, None), None, &Err(Refusal::Malformed));
    assert!(
        line.starts_with("2027-01-15T08:00:00Z uid=? pid=? verb=? refused=malformed"),
        "{line}"
    );
    assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
    for v in Verb::ALL {
        assert_eq!(Verb::from_word(v.word()), Some(v));
        assert_eq!(parse_request(v.request().as_bytes()), Ok(v));
    }
}

/// The client against a server of the test's own on a socket in a temporary folder: one line each way, a missing
/// socket is "not installed", a server that hangs up without a word is a failure.
#[cfg(unix)]
#[test]
fn the_client_asks_one_line_and_reads_one_back() {
    use crate::fixd_client::{Asked, ask_at};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    let dir = std::env::temp_dir().join(format!("dzfx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("f.sock");
    assert_eq!(
        ask_at(&sock, Verb::Reload, Duration::from_secs(1)),
        Asked::NotInstalled
    );
    let listener = UnixListener::bind(&sock).unwrap();
    let server = std::thread::spawn(move || {
        let mut said = Vec::new();
        for i in 0..3 {
            let (mut s, _) = listener.accept().unwrap();
            if i == 2 {
                drop(s);
                continue;
            }
            let mut line = String::new();
            BufReader::new(&s).read_line(&mut line).unwrap();
            said.push(line.clone());
            let keep = Mem::default();
            if i == 1 {
                keep.save(&format!("reload {}\n", (T0 + 3599) * 1000));
            }
            let r = handle(
                line.as_bytes(),
                PEER,
                &cfg(),
                &Fake::default(),
                &keep,
                at(3600),
            );
            s.write_all(r.line().as_bytes()).unwrap();
        }
        said
    });
    let Asked::Done(r) = ask_at(&sock, Verb::Reload, Duration::from_secs(2)) else {
        panic!("not done")
    };
    assert_eq!(r.verb.as_deref(), Some("reload"));
    let rate = ask_at(&sock, Verb::Reload, Duration::from_secs(2));
    assert!(
        matches!(&rate, Asked::Refused(r) if r.refused.as_deref() == Some("rate")),
        "{rate:?}"
    );
    assert!(
        rate.done_or_recent(),
        "a reload held off by the limit was just done"
    );
    assert!(matches!(
        ask_at(&sock, Verb::Reload, Duration::from_secs(2)),
        Asked::Failed(_)
    ));
    assert_eq!(
        server.join().unwrap(),
        ["{\"verb\":\"reload\"}\n", "{\"verb\":\"reload\"}\n"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
