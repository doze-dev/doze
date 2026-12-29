//! A port another process holds (the PortClash board, Go `serve/portclash.go`): what holds the port a crash could not
//! have (its daemon's `held_by` says which) now, from `lsof` (or `ss` where there is none, on Linux). A lookup is a
//! fork and tens of milliseconds, so each port's answer is kept for a few seconds, and a page asks off the UI thread.
#![allow(clippy::disallowed_methods, reason = "the app runs it with `aside`")]

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// The process listening on a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub port: u16,
    pub pid: i64,
    pub command: String,
    /// It is a doze program: the page words it differently, since stopping it is not the way out.
    pub doze: bool,
    /// Which stack's service it is, when it is one.
    pub stack: String,
    pub service: String,
}

/// How long an answer is kept.
const KEPT: Duration = Duration::from_secs(3);

type Seen = HashMap<u16, (Instant, Option<Holder>)>;

static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(Mutex::default);

/// What listens on `port`, looked up at most every few seconds; `None` when nothing is found.
pub fn holder(port: u16) -> Option<Holder> {
    if let Ok(seen) = SEEN.lock()
        && let Some((at, h)) = seen.get(&port)
        && at.elapsed() < KEPT
    {
        return h.clone();
    }
    let h = lsof(port).or_else(|| ss(port));
    if let Ok(mut seen) = SEEN.lock() {
        seen.insert(port, (Instant::now(), h.clone()));
    }
    h
}

/// Forgets a port's holder: doze just stopped it.
pub fn forget(port: u16) {
    if let Ok(mut seen) = SEEN.lock() {
        seen.remove(&port);
    }
}

fn lsof(port: u16) -> Option<Holder> {
    let out = doze_os::start::program("lsof")
        .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Fpcn"])
        .output()
        .ok()?;
    parse_lsof(port, &String::from_utf8_lossy(&out.stdout))
}

// fuzz:parser fuzz_port
/// `lsof -Fpcn`: `p<pid>` and `c<command>`, then `n<address>` for each socket. Several programs may have the port, each at
/// an address of its own: the one in a stack's way is taken, and the first of those that are no different.
pub fn parse_lsof(port: u16, out: &str) -> Option<Holder> {
    let mut best: Option<(u8, Holder)> = None;
    let mut take = |rank: u8, h: Holder| {
        if best.as_ref().is_none_or(|(b, _)| rank < *b) {
            best = Some((rank, h));
        }
    };
    let (mut pid, mut command) = (0i64, String::new());
    for line in out.lines() {
        match line.split_at_checked(1) {
            Some(("p", p)) => (pid, command) = (p.trim().parse().unwrap_or(0), String::new()),
            Some(("c", c)) if pid > 0 => {
                c.clone_into(&mut command);
                take(u8::MAX, held(port, pid, command.clone()));
            }
            Some(("n", at)) if pid > 0 => take(in_the_way(at), held(port, pid, command.clone())),
            _ => {}
        }
    }
    best.map(|(_, h)| h)
}

/// How surely who listens at `at` is in the way of a stack, which listens at 127.0.0.1 first and then at `::1`: least is
/// most.
fn in_the_way(at: &str) -> u8 {
    match at.rsplit_once(':').map_or("", |(host, _)| host) {
        "127.0.0.1" => 0,
        "[::1]" => 1,
        "*" | "0.0.0.0" | "[::]" => 2,
        _ => 3,
    }
}

fn ss(port: u16) -> Option<Holder> {
    let out = doze_os::start::program("ss")
        .args(["-ltnpH", &format!("sport = :{port}")])
        .output()
        .ok()?;
    let out = String::from_utf8_lossy(&out.stdout);
    let at = |line: &str| in_the_way(line.split_whitespace().nth(3).unwrap_or_default());
    let line = out.lines().min_by_key(|l| at(l))?;
    parse_ss(port, line)
}

// fuzz:parser fuzz_port
/// `ss -ltnp`: `… users:(("node",pid=7731,fd=20))`.
pub fn parse_ss(port: u16, out: &str) -> Option<Holder> {
    let (_, rest) = out.split_once("((\"")?;
    let (command, rest) = rest.split_once('"')?;
    let (_, rest) = rest.split_once("pid=")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let pid = digits.parse().ok().filter(|&p: &i64| p > 0)?;
    Some(held(port, pid, command.to_owned()))
}

fn held(port: u16, pid: i64, command: String) -> Holder {
    Holder {
        port,
        pid,
        doze: command == "doze" || command.starts_with("doze-"),
        command,
        stack: String::new(),
        service: String::new(),
    }
}

/// Marks a holder that is one of doze's own: a service of a stack the hub knows (its pid, or its parent's, is that
/// service's), so the page says which and does not offer to stop it. `stacks` are (stack, service, pid).
pub fn owned_by<'a>(h: &mut Holder, stacks: impl IntoIterator<Item = (&'a str, &'a str, i64)>) {
    let parent = doze_os::start::program("ps")
        .args(["-o", "ppid=", "-p", &h.pid.to_string()])
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<i64>()
                .ok()
        })
        .filter(|&p| p > 1);
    for (stack, service, pid) in stacks {
        if pid > 0 && (pid == h.pid || Some(pid) == parent) {
            h.doze = true;
            stack.clone_into(&mut h.stack);
            service.clone_into(&mut h.service);
            return;
        }
    }
}

/// Where doze listens on 127.0.0.1 for `v`: its port, and each it has beside that.
pub fn listeners(v: &doze_control::InstanceView) -> impl Iterator<Item = &str> {
    let beside = v.ports.iter().map(|p| p.localhost.as_str());
    std::iter::once(v.localhost.as_str()).chain(beside)
}

/// Marks a holder that is a stack's daemon listening on 127.0.0.1 for one of its instances (an app's fixed port, a
/// container's `host_port`, any port with names off): that instance, so the page says "inbox in keeper" rather than
/// "another doze program". `listeners` are (stack, instance, `localhost`) as the daemons report them.
pub fn fronted_by<'a>(
    h: &mut Holder,
    listeners: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
) {
    if !h.stack.is_empty() {
        return;
    }
    let want = format!("127.0.0.1:{}", h.port);
    if let Some((stack, service, _)) = listeners.into_iter().find(|(_, _, l)| *l == want) {
        h.doze = true;
        stack.clone_into(&mut h.stack);
        service.clone_into(&mut h.service);
    }
}

#[cfg(test)]
mod tests {
    use super::{fronted_by, listeners, parse_lsof, parse_ss};

    #[test]
    fn a_daemon_holding_a_port_for_an_instance_names_it() {
        let mut h = parse_lsof(18025, "p47172\ncdoze\n").unwrap();
        let listeners = [
            ("keeper", "api", "127.0.0.1:3000"),
            ("keeper", "inbox", "127.0.0.1:18025"),
        ];
        fronted_by(&mut h, listeners);
        assert_eq!(
            (h.doze, h.stack.as_str(), h.service.as_str()),
            (true, "keeper", "inbox")
        );
        let mut other = parse_lsof(9, "p1\ncnginx\n").unwrap();
        fronted_by(&mut other, listeners);
        assert!(other.stack.is_empty() && !other.doze);
    }

    #[test]
    fn a_page_beside_the_main_port_names_its_instance() {
        let port = |at: &str| doze_control::PortView {
            localhost: at.into(),
            ..doze_control::PortView::default()
        };
        let v = doze_control::InstanceView {
            localhost: "127.0.0.1:5672".into(),
            ports: vec![port("127.0.0.1:15672"), port("")],
            ..doze_control::InstanceView::default()
        };
        let mut h = parse_lsof(15672, "p47172\ncdoze\n").unwrap();
        fronted_by(&mut h, listeners(&v).map(|at| ("shop", "queue", at)));
        assert_eq!((h.stack.as_str(), h.service.as_str()), ("shop", "queue"));
    }

    #[test]
    fn holders_from_lsof_and_ss() {
        let h = parse_lsof(7799, "p4242\ncnode\nf20\np9\ncother\n").unwrap();
        assert_eq!((h.pid, h.command.as_str(), h.doze), (4242, "node", false));
        assert!(parse_lsof(7799, "").is_none());
        // Stop is offered for the one in the way, not for whoever has the port at another address.
        let both = "p8\ncssh\nn*:7799\np9\ncnode\nn[::1]:7799\n";
        assert_eq!(parse_lsof(7799, both).map(|h| h.pid), Some(9));
        let s = parse_ss(
            3000,
            "LISTEN 0 511 *:3000 *:* users:((\"doze-kafka\",pid=7731,fd=20))",
        )
        .unwrap();
        assert_eq!(
            (s.pid, s.command.as_str(), s.doze),
            (7731, "doze-kafka", true)
        );
        assert!(parse_ss(1, "users:((\"x\",pid=0,fd=1))").is_none());
    }
}
