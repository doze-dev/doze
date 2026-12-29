//! Who holds the port a start could not listen on, said first in the failure ("127.0.0.1:8025 is held by post's
//! mail"): the engine quotes the process's own words ("bind: address already in use"); this daemon knows its own
//! listeners, and asks the other stacks' daemons about theirs. A port nobody doze knows holds is named by its process
//! (`lsof`, `ss` on Linux without it).
//!
//! One answer, said twice: in words, first in the failure, and as `InstanceView::held_by`, kept here beside the line
//! it wrote ([`Said`]), so a page acts on who holds the port without reading the words back.

use crate::front::Front;
use doze_control::{Client, HeldByView, InstanceView, PortView, Snapshot};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long another stack's daemon is given to say what it runs.
const ASK_FOR: Duration = Duration::from_secs(1);

/// How many answers are kept: one per failing instance is all a view asks for; the oldest go first.
const KEPT: usize = 64;

/// The answers this daemon gave, each beside the line it wrote first in a failure.
#[derive(Debug, Default)]
pub(crate) struct Said(Mutex<VecDeque<(String, HeldByView)>>);

impl Said {
    fn note(&self, line: String, held: HeldByView) {
        let Ok(mut said) = self.0.lock() else { return };
        said.retain(|(l, _)| *l != line);
        if said.len() >= KEPT {
            said.pop_front();
        }
        said.push_back((line, held));
    }

    /// Who holds the port, when `last_error` is a failure this daemon explained: its first line is the one written.
    pub(crate) fn of(&self, last_error: &str) -> Option<HeldByView> {
        let first = last_error.lines().next()?;
        let said = self.0.lock().ok()?;
        said.iter()
            .rev()
            .find(|(line, _)| first.starts_with(line.as_str()))
            .map(|(_, h)| h.clone())
    }
}

/// Has `engine` ask, for each failed start, who holds the port it names; each answer is kept in `said`.
pub(crate) fn explain(
    engine: &doze_engine::Engine,
    front: Arc<Front>,
    (stack, folder): (String, PathBuf),
    said: Arc<Said>,
) {
    let home = doze_os::home::doze_home().ok();
    engine.explain_failures_with(Arc::new(move |text: &str| {
        let (addr, port) = bind_failure(text)?;
        let own = front.on_localhost(port);
        let at = addr.rsplit_once(':').map_or("", |(host, _)| host);
        let pid = own.is_none().then(|| listener(at, port)).flatten();
        let others = match (&pid, &home) {
            (Some(_), Some(h)) => stacks(h),
            _ => Vec::new(),
        };
        let mut held = holder(port, own.as_deref(), &stack, pid.as_ref(), &others)?;
        held.address = addr;
        let mut line = format!("{} is held by {}", held.address, words(&held));
        if let Some(namesake) = namesake(&held, &stack, &folder, &others) {
            line.push_str(&namesake);
        }
        said.note(line.clone(), held);
        Some(line)
    }));
}

/// What is said of a holder whose project has the same stack name as this one, `stack` in `folder`: "tw's db" would
/// be this project's own to whoever reads it. How this one gets another name goes with it for a git worktree.
fn namesake(
    held: &HeldByView,
    stack: &str,
    folder: &Path,
    others: &[(Option<u32>, Snapshot)],
) -> Option<String> {
    if held.own || held.stack != stack {
        return None;
    }
    let (_, its) = others.iter().find(|(_, s)| s.stack == stack)?;
    let how = crate::worktree::own_name(stack, folder, Path::new(&its.dir));
    let how = how.map(|h| format!(". {h}")).unwrap_or_default();
    Some(format!(
        " in {}, another project with this stack name{how}",
        its.dir
    ))
}

/// The address and port a bind failure names, in the words Go, Node, Python and Ruby use for it ("address already in
/// use", `EADDRINUSE`): `127.0.0.1:8025`, or `port 3000` when it bound every address (`:::3000`, `0.0.0.0:3000`).
pub(crate) fn bind_failure(text: &str) -> Option<(String, u16)> {
    text.lines().find_map(|line| {
        let lower = line.to_ascii_lowercase();
        if !["address already in use", "eaddrinuse"]
            .iter()
            .any(|w| lower.contains(w))
        {
            return None;
        }
        let (host, port) = last_address(line)?;
        let any = matches!(host.as_str(), "" | "::" | "[::]" | "0.0.0.0" | "*");
        Some((
            if any {
                format!("port {port}")
            } else {
                format!("{host}:{port}")
            },
            port,
        ))
    })
}

/// The last `host:port` in `line`: two to five digits after a colon, not followed by a word character.
fn last_address(line: &str) -> Option<(String, u16)> {
    let b = line.as_bytes();
    let mut found = None;
    for (i, _) in line.match_indices(':') {
        let rest = b.get(i + 1..).unwrap_or_default();
        let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
        let after = rest.get(digits).copied();
        if !(2..=5).contains(&digits)
            || after.is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            continue;
        }
        let Some(port) = line
            .get(i + 1..i + 1 + digits)
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|p| *p > 0)
        else {
            continue;
        };
        let head = line.get(..i).unwrap_or_default();
        let start = head
            .rfind(|c: char| {
                !(c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '[' | ']' | '-'))
            })
            .map_or(0, |p| p + 1);
        let host = head.get(start..).unwrap_or_default().trim_end_matches(':');
        found = Some((host.to_owned(), port));
    }
    found
}

/// Who holds `port`: this stack's instance (`own`), another stack's instance or daemon (`others`, each daemon's pid and
/// what it said), else the listening process itself. `None` when nothing listens there now. The address is the
/// caller's to fill.
pub(crate) fn holder(
    port: u16,
    own: Option<&str>,
    stack: &str,
    pid: Option<&(u32, String)>,
    others: &[(Option<u32>, Snapshot)],
) -> Option<HeldByView> {
    let at = |stack: &str, service: &str| HeldByView {
        port,
        stack: stack.to_owned(),
        service: service.to_owned(),
        ..HeldByView::default()
    };
    if let Some(name) = own {
        return Some(HeldByView {
            own: true,
            ..at(stack, name)
        });
    }
    let (pid, command) = pid?;
    let local = format!("{}:{port}", doze_bind::LOOPBACK);
    for (daemon, snap) in others {
        let by_pid = snap
            .instances
            .iter()
            .find(|v| v.pid > 0 && v.pid == i64::from(*pid));
        let has = |v: &InstanceView| {
            let beside = |p: &PortView| p.localhost == local || port_of(&p.address) == Some(port);
            v.localhost == local || port_of(&v.endpoint) == Some(port) || v.ports.iter().any(beside)
        };
        let by_port = || snap.instances.iter().find(|v| has(v));
        if let Some(v) = by_pid {
            return Some(at(&snap.stack, &v.name));
        }
        if *daemon == Some(*pid) {
            return Some(at(&snap.stack, by_port().map_or("", |v| v.name.as_str())));
        }
    }
    Some(HeldByView {
        pid: i64::from(*pid),
        command: command.clone(),
        ..at("", "")
    })
}

/// Who has `port` of 127.0.0.1 now, in words: an instance of `d`, another stack's, or a process (blocking). `six`: who has it
/// at `::1` counts too, for doze would listen at both.
pub(crate) fn who(d: &crate::Daemon, port: u16, six: bool) -> Option<String> {
    let own = d
        .inner
        .live
        .as_ref()
        .and_then(|l| l.front().on_localhost(port));
    who_else((port, six), own.as_deref(), &d.engine().stack().name)
}

/// [`who`] with no daemon at hand: `own` is what `stack` itself has there.
pub(crate) fn who_else((port, six): (u16, bool), own: Option<&str>, stack: &str) -> Option<String> {
    let there = || listeners(port, |all| on_localhost(six, all));
    let pid = own.is_none().then(there).flatten();
    let others = match (&pid, doze_os::home::doze_home()) {
        (Some(_), Ok(home)) => stacks(&home),
        _ => Vec::new(),
    };
    holder(port, own, stack, pid.as_ref(), &others).map(|h| words(&h))
}

/// Who holds a port, in words (doze-display's one way to say it).
pub(crate) fn words(h: &HeldByView) -> String {
    h.words().who()
}

fn port_of(endpoint: &str) -> Option<u16> {
    endpoint.rsplit_once(':')?.1.parse().ok()
}

/// Every other running stack's daemon pid and what it runs (this daemon's own left out).
fn stacks(home: &Path) -> Vec<(Option<u32>, Snapshot)> {
    let me = std::process::id();
    doze_projects::running(home)
        .into_iter()
        .filter(|r| r.pid != Some(me))
        .filter_map(|r| {
            let socket: PathBuf = r.socket;
            let snap = Client::socket(socket)
                .with_timeout(Some(ASK_FOR))
                .dial()
                .and_then(|c| c.snapshot())
                .ok()?;
            Some((r.pid, snap))
        })
        .collect()
}

/// How long the system may take to say who listens.
const SAID_WITHIN: Duration = Duration::from_secs(5);

/// The process listening on TCP `port` of `at` (`127.0.0.1`, `[::1]`), or else of any address: its pid and command. Two
/// programs may each have the port, at an address of its own.
fn listener(at: &str, port: u16) -> Option<(u32, String)> {
    listeners(port, |all| nearest(at, all))
}

/// The one that `picks` takes of the processes that listen on TCP `port`, whatever their address.
fn listeners(
    port: u16,
    picks: impl Fn(Vec<Listens>) -> Option<(u32, String)>,
) -> Option<(u32, String)> {
    let said = |cmd: &mut Command| doze_os::process::output_within(cmd, SAID_WITHIN).ok();
    let spec = format!("-iTCP:{port}");
    let lsof = said(doze_os::start::program("lsof").args(["-nP", &spec, "-sTCP:LISTEN", "-Fpcn"]))
        .and_then(|out| picks(parse_lsof(&out)));
    lsof.or_else(|| {
        let out =
            said(doze_os::start::program("ss").args(["-ltnpH", &format!("sport = :{port}")]))?;
        picks(out.lines().filter_map(parse_ss).collect())
    })
}

/// One that listens: at which address (without its port), its pid and command.
type Listens = (String, (u32, String));

/// The one at `at`, else at every address, else the first.
fn nearest(at: &str, all: Vec<Listens>) -> Option<(u32, String)> {
    let far = |host: &str| match host {
        h if h == at => 0,
        "*" | "0.0.0.0" | "[::]" => 1,
        _ => 2,
    };
    all.into_iter()
        .min_by_key(|(host, _)| far(host))
        .map(|(_, who)| who)
}

/// The one a client of 127.0.0.1 reaches, or with `six` one of `localhost`. Whoever has the port at another address of this
/// machine only (its LAN address, a name's) is in nobody's way.
fn on_localhost(six: bool, all: Vec<Listens>) -> Option<(u32, String)> {
    let far = |host: &str| match host {
        "127.0.0.1" => Some(0),
        "*" | "0.0.0.0" | "[::]" => Some(1),
        "[::1]" if six => Some(2),
        _ => None,
    };
    let there = all
        .into_iter()
        .filter_map(|(host, who)| Some((far(&host)?, who)));
    there.min_by_key(|(far, _)| *far).map(|(_, who)| who)
}

/// `lsof -Fpcn`: `p<pid>`, `c<command>`, then `n<address>` for each socket.
fn parse_lsof(out: &str) -> Vec<Listens> {
    let (mut pid, mut command) = (0, String::new());
    let mut all = Vec::new();
    for line in out.lines() {
        match line.split_at_checked(1) {
            Some(("p", its)) => pid = its.trim().parse().unwrap_or(0),
            Some(("c", its)) => its.clone_into(&mut command),
            Some(("n", at)) if pid > 0 => {
                let host = at.rsplit_once(':').map_or(at, |(h, _)| h);
                all.push((host.to_owned(), (pid, command.clone())));
            }
            _ => {}
        }
    }
    all
}

/// A line of `ss -ltnpH`: `LISTEN 0 511 127.0.0.1:3000 0.0.0.0:* users:(("node",pid=7731,fd=20))`.
fn parse_ss(out: &str) -> Option<Listens> {
    let at = out.split_whitespace().nth(3)?;
    let host = at.rsplit_once(':').map_or(at, |(h, _)| h).to_owned();
    let (_, rest) = out.split_once("((\"")?;
    let (command, rest) = rest.split_once('"')?;
    let (_, rest) = rest.split_once("pid=")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let pid = digits.parse().ok().filter(|p: &u32| *p > 0)?;
    Some((host, (pid, command.to_owned())))
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;
