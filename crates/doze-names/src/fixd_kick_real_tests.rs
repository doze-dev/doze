use super::*;
use crate::fixd::run::Running;
use std::time::Instant;

/// A machine whose `launchctl kickstart` is `/bin/sh -c <script>`.
struct StandIn {
    running: RefCell<Running>,
    script: &'static str,
}

impl StandIn {
    fn new(script: &'static str, give_up: Duration) -> StandIn {
        StandIn {
            running: RefCell::new(Running::giving_up_after(give_up)),
            script,
        }
    }

    /// Reaps until nothing is left running, or `within` passes: whether nothing is.
    fn drained(&self, within: Duration) -> bool {
        let end = Instant::now() + within;
        loop {
            self.running.borrow_mut().reap();
            if self.running.borrow().waiting() == 0 {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Machine for StandIn {
    fn run(&self, _: &str, _: &[&str]) -> Result<(), String> {
        Err("not a kick".into())
    }
    fn run_within(&self, program: &str, args: &[&str], bound: Duration) -> Waited {
        assert_eq!(format!("{program} {}", args.join(" ")), KICKSTART);
        let mut sh = std::process::Command::new("/bin/sh");
        sh.args(["-c", self.script]);
        self.running.borrow_mut().command_within(
            sh,
            "/bin/launchctl kickstart system/dev.doze.netd",
            bound,
        )
    }
    fn run_input(&self, _: &str, _: &[&str], _: &str) -> Result<(), String> {
        Err("not a kick".into())
    }
    fn read(&self, _: &Path) -> Existing {
        Existing::Absent
    }
    fn write_whole(&self, _: &Path, _: &Path, _: &str) -> Result<(), String> {
        Err("not a kick".into())
    }
}

/// Whether `pid` is still a process (a zombie included): `ps` lists it.
fn listed(pid: u32) -> bool {
    let out = std::process::Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    !String::from_utf8_lossy(&out.stdout).trim().is_empty()
}

/// A row: its name, the stand-in's script, the answer (its said, or a failure's words), how many programs are left
/// running at the answer, and how soon they are reaped.
type Row = (
    &'static str,
    &'static str,
    Result<&'static str, &'static str>,
    usize,
    Duration,
);

/// The state table again, with real programs and the real bound: every answer within KICK_WAIT and a little
/// (the poll and the spawn), and every program reaped in the end, no zombie left, one killed only when stuck.
#[test]
fn kick_netd_answers_within_the_bound_whatever_kickstart_does() {
    let slack = Duration::from_millis(500);
    let rows: [Row; 4] = [
        (
            "returns at once, ok",
            "exit 0",
            Ok(Verb::KickNetd.says()),
            0,
            Duration::ZERO,
        ),
        (
            "returns at once, an error",
            "echo 'Could not find service \"dev.doze.netd\"' >&2; exit 113",
            Err("Could not find service \"dev.doze.netd\""),
            0,
            Duration::ZERO,
        ),
        // launchd's throttle runs out after the bound, and the kickstart returns then: reaped, not killed.
        (
            "late",
            "exec sleep 2",
            Ok(KICK_HELD),
            1,
            Duration::from_secs(3),
        ),
        // Never returns: killed at the give-up (3 s here, a minute in fixd), and reaped.
        (
            "never within the bound",
            "exec sleep 600",
            Ok(KICK_HELD),
            1,
            Duration::from_secs(5),
        ),
    ];
    for (name, script, want, left, reaped) in rows {
        let m = StandIn::new(script, Duration::from_secs(3));
        let start = Instant::now();
        let r = kick(&m, &Mem::default(), &mut Memory::default(), 0);
        let took = start.elapsed();
        assert!(took < KICK_WAIT + slack, "{name}: answered after {took:?}");
        match want {
            Ok(said) => assert!(r.ok && r.said == said, "{name}: {r:?}"),
            Err(said) => {
                assert_eq!(r.refused.as_deref(), Some("failed"), "{name}: {r:?}");
                assert!(
                    r.said.contains(said) && r.said.contains("113"),
                    "{name}: {r:?}"
                );
                assert!(
                    took < slack,
                    "{name}: an error is answered at once ({took:?})"
                );
            }
        }
        assert_eq!(m.running.borrow().waiting(), left, "{name}");
        if left > 0 {
            assert!(took >= KICK_WAIT, "{name}: waited the bound out ({took:?})");
        }
        let pids = m.running.borrow().pids();
        assert!(m.drained(reaped), "{name}: still running after {reaped:?}");
        for pid in pids {
            assert!(!listed(pid), "{name}: pid {pid} left behind (a zombie?)");
        }
    }
}

/// A late kickstart is left to finish, not killed: it runs to its own end, and only then is it reaped.
#[test]
fn a_late_kickstart_is_reaped_when_it_ends_not_killed() {
    let dir = std::env::temp_dir().join(format!("dzfk-late-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mark = dir.join("ran-to-the-end");
    let mut running = Running::default();
    let mut sh = std::process::Command::new("/bin/sh");
    sh.args(["-c", &format!("sleep 1; : > '{}'", mark.display())]);
    assert_eq!(
        running.command_within(sh, "stand-in", Duration::from_millis(200)),
        Waited::Late
    );
    let end = Instant::now() + Duration::from_secs(5);
    while running.waiting() > 0 && Instant::now() < end {
        running.reap();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(running.waiting(), 0);
    assert!(mark.exists(), "ran to its end");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program that is not there is a failure at once, with nothing left running.
#[test]
fn a_program_that_is_not_there_is_a_failure_at_once() {
    let mut running = Running::default();
    let start = Instant::now();
    let w = running.run_within("/nonexistent/launchctl", &["kickstart", "x"], KICK_WAIT);
    assert!(
        matches!(&w, Waited::Exited(Err(e)) if e.starts_with("/nonexistent/launchctl kickstart x: ")),
        "{w:?}"
    );
    assert!(start.elapsed() < Duration::from_millis(500));
    assert_eq!(running.waiting(), 0);
}

/// What the owner saw (2026-12-05): an ask over the socket, while launchd holds netd back, gave up at its 5 s. Now
/// the ask is answered within the bound, done, with launchd's throttle said.
#[test]
fn an_ask_to_kick_inside_the_throttle_is_answered_in_time() {
    use crate::fixd_client::{Asked, TIMEOUT, ask_at};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    let dir = std::env::temp_dir().join(format!("dzfk-ask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("f.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let server = std::thread::spawn(move || {
        let m = StandIn::new("exec sleep 600", Duration::from_secs(2));
        let (mut s, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&s).read_line(&mut line).unwrap();
        let r = kick_line(&m, line.as_bytes());
        s.write_all(r.line().as_bytes()).unwrap();
        drop(s);
        m.drained(Duration::from_secs(4))
    });
    let start = Instant::now();
    let asked = ask_at(&sock, Verb::KickNetd, TIMEOUT);
    let took = start.elapsed();
    assert!(
        matches!(&asked, Asked::Done(r) if r.said == KICK_HELD),
        "{asked:?}"
    );
    assert!(took < Duration::from_secs(2), "answered after {took:?}");
    assert!(server.join().unwrap(), "the stuck stand-in was reaped");
    let _ = std::fs::remove_dir_all(&dir);
}

fn kick_line(m: &dyn Machine, line: &[u8]) -> Reply {
    handle(
        line,
        PEER,
        &cfg(),
        (m, &Mem::default()),
        &mut Memory::default(),
        at(0),
    )
}
