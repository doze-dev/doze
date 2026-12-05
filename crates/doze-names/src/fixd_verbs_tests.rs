use super::*;

/// A machine that records what fixd does to it and does it to a map of files.
#[derive(Default)]
struct Fake {
    ran: RefCell<Vec<String>>,
    files: RefCell<std::collections::BTreeMap<PathBuf, String>>,
    fail: Option<&'static str>,
    /// How a bounded run ends ([`Machine::run_within`]); exited, by `fail`, when not said.
    within: Option<Waited>,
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
    fn run_within(&self, program: &str, args: &[&str], _: Duration) -> Waited {
        match &self.within {
            Some(w) => {
                self.ran
                    .borrow_mut()
                    .push(format!("{program} {}", args.join(" ")));
                w.clone()
            }
            None => Waited::Exited(self.run(program, args)),
        }
    }
    fn run_input(&self, program: &str, args: &[&str], input: &str) -> Result<(), String> {
        self.ran.borrow_mut().push(format!(
            "{program} {}<<< {}",
            args.iter().map(|a| format!("{a} ")).collect::<String>(),
            input.trim_end()
        ));
        match self.fail {
            Some(p) if p == program => Err(format!("{program} failed")),
            _ => Ok(()),
        }
    }
    fn read(&self, path: &Path) -> Existing {
        match self.files.borrow().get(path) {
            Some(t) if t == "\u{fffd}unreadable" => Existing::Unreadable,
            Some(t) => Existing::Text(t.clone()),
            None => Existing::Absent,
        }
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
    /// A disk that will not take the state file.
    full: bool,
}

impl Keep for Mem {
    fn load(&self) -> String {
        self.state.borrow().clone()
    }
    fn save(&self, text: &str) -> Result<(), String> {
        if self.full {
            return Err("no space left on device".into());
        }
        *self.state.borrow_mut() = text.to_owned();
        Ok(())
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
        (&m, &keep),
        &mut Memory::default(),
        at(0),
    );
    assert!(r.ok, "{r:?}");
    assert_eq!(
        *m.ran.borrow(),
        [
            "/usr/sbin/scutil <<< notify State:/Network/PrivateDNS",
            "/usr/bin/killall -HUP mDNSResponder",
            "/usr/bin/dscacheutil -flushcache"
        ]
    );

    let m = Fake::default();
    let r = handle(
        &Verb::ZoneRoute.request().into_bytes(),
        PEER,
        &cfg(),
        (&m, &keep),
        &mut Memory::default(),
        at(0),
    );
    assert!(r.ok, "{r:?}");
    assert_eq!(
        *m.ran.borrow(),
        [
            "write /etc/resolver/doze via /etc/.doze-resolver-doze.tmp",
            "/usr/sbin/scutil <<< notify State:/Network/PrivateDNS",
            "/usr/bin/killall -HUP mDNSResponder",
            "/usr/bin/dscacheutil -flushcache"
        ]
    );
    assert_eq!(
        m.read(Path::new("/etc/resolver/doze")),
        Existing::Text("nameserver 127.0.0.1\nport 5323\n".into())
    );

    let m = Fake::default();
    let r = handle(
        &Verb::KickNetd.request().into_bytes(),
        PEER,
        &cfg(),
        (&m, &keep),
        &mut Memory::default(),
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
        (&m, &keep),
        &mut Memory::default(),
        at(0),
    );
    assert_eq!(r.refused.as_deref(), Some("foreign"), "{r:?}");
    assert!(
        m.ran.borrow().is_empty(),
        "nothing written, nothing reloaded"
    );
    // doze's, for another port: dns-setup's to change, not a repair's. One that cannot be read as text: never taken
    // for absent.
    for (i, text) in ["nameserver 127.0.0.1\nport 1\n", "\u{fffd}unreadable"]
        .into_iter()
        .enumerate()
    {
        m.files
            .borrow_mut()
            .insert(PathBuf::from("/etc/resolver/doze"), text.into());
        let at_s = 10 * (u64::try_from(i).unwrap() + 1);
        let r = handle(
            &Verb::ZoneRoute.request().into_bytes(),
            PEER,
            &cfg(),
            (&m, &keep),
            &mut Memory::default(),
            at(at_s),
        );
        assert_eq!(r.refused.as_deref(), Some("foreign"), "{text:?}: {r:?}");
    }
    assert!(m.ran.borrow().is_empty());
    // doze's own for this port: written again.
    m.files
        .borrow_mut()
        .insert(PathBuf::from("/etc/resolver/doze"), zone_route_text(5323));
    let r = handle(
        &Verb::ZoneRoute.request().into_bytes(),
        PEER,
        &cfg(),
        (&m, &keep),
        &mut Memory::default(),
        at(40),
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
                keep.save(&format!("reload {}\n", (T0 + 3599) * 1000))
                    .unwrap();
            }
            let r = handle(
                line.as_bytes(),
                PEER,
                &cfg(),
                (&Fake::default(), &keep),
                &mut Memory::default(),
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

/// configd is poked first, by scutil reading the notify on its standard input (no shell); a poke that fails is the
/// reload's failure, and nothing after it runs.
#[test]
fn a_reload_pokes_configd_first_and_its_failure_is_the_reloads() {
    let m = Fake {
        fail: Some("/usr/sbin/scutil"),
        ..Fake::default()
    };
    let r = handle(
        &Verb::Reload.request().into_bytes(),
        PEER,
        &cfg(),
        (&m, &Mem::default()),
        &mut Memory::default(),
        at(0),
    );
    assert_eq!(r.refused.as_deref(), Some("failed"), "{r:?}");
    assert_eq!(
        *m.ran.borrow(),
        ["/usr/sbin/scutil <<< notify State:/Network/PrivateDNS"]
    );
}

/// The memory between asks: the limits as a floor, the refusal lines held back, root's files.
#[path = "fixd_memory_tests.rs"]
mod memory;

/// kick-netd answered within its bound, whatever launchctl kickstart does: its state table, two kicks inside the
/// throttle, and real programs standing in for launchctl.
#[path = "fixd_kick_tests.rs"]
mod kick;

/// The hidden `doze __fixd-ask`: a bad use is said, with exit 2, before anything is asked (a real ask is the
/// machine's and never runs here).
#[test]
fn the_ask_command_refuses_a_bad_use_before_asking() {
    use crate::fixd_client::ask_command;
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    for bad in [&[][..], &["--line"], &["reload", "kick-netd"]] {
        let (said, code) = ask_command(&s(bad));
        assert!(
            said.starts_with("usage: doze __fixd-ask"),
            "{bad:?}: {said}"
        );
        assert_eq!(code, 2);
    }
    let (said, code) = ask_command(&s(&["shell"]));
    assert!(said.contains("no such verb \"shell\""), "{said}");
    assert_eq!(code, 2);
}

/// A fixd that takes the connection and never answers: the ask ends at its timeout and says so plainly (macOS's
/// EAGAIN, "Resource temporarily unavailable (os error 35)", is what the read gives).
#[cfg(unix)]
#[test]
fn an_ask_with_no_answer_says_fixd_did_not_answer_in_time() {
    use crate::fixd_client::{Asked, ask_at};
    use std::os::unix::net::UnixListener;
    let dir = std::env::temp_dir().join(format!("dzfx-slow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("f.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let held = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        std::thread::sleep(Duration::from_millis(600));
        drop(s);
    });
    let got = ask_at(&sock, Verb::Reload, Duration::from_millis(300));
    assert_eq!(
        got,
        Asked::Failed("fixd did not answer within 0.3 s".into())
    );
    held.join().unwrap();
    assert_eq!(crate::fixd_client::TIMEOUT, Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(&dir);
}
