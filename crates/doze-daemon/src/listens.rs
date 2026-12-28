//! Which ports of this machine some program listens at, as the system lists them. Nothing is opened for it: whoever tries a
//! port by listening there is in the way of a program that starts in that moment, and of another doze that looks too.
//!
//! | System  | Where it says so                                    |
//! |---------|-----------------------------------------------------|
//! | Linux   | `/proc/net/{tcp,tcp6,udp,udp6}`                     |
//! | macOS   | `netstat -an -p tcp`, and `udp` (a few milliseconds) |
//! | Windows | `netstat -an`                                       |
//!
//! A Mac from macOS 27 on shows it only to programs that a developer known to Apple signed, and to those these start; to
//! others the list is empty. `lsof` still says there what this person's own programs have. It takes a tenth of a second, so
//! one list serves for a moment; what is in it is looked at again.

use doze_order::Distinct;
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long one list of `lsof` serves.
const SERVES: Duration = Duration::from_secs(1);

/// The ports of `localhost` that are somebody's: at 127.0.0.1 or `::1` ([`doze_bind::localhost`]), those at every address
/// of this machine with them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Listens {
    pub(crate) tcp: BTreeSet<u16>,
    pub(crate) udp: BTreeSet<u16>,
    /// Only this person's programs are in it.
    pub(crate) own: bool,
}

impl Listens {
    /// As it is now; `None`: this system does not say.
    pub(crate) fn now() -> Option<Listens> {
        if cfg!(target_os = "linux") {
            let read = |name: &str| std::fs::read_to_string(format!("/proc/net/{name}"));
            // A machine without IPv6 has no second list.
            let both = |p: &str| Some([read(p).ok()?, read(&format!("{p}6")).unwrap_or_default()]);
            let (tcp, udp) = (both("tcp")?, both("udp")?);
            return Some(Listens {
                tcp: tcp.iter().flat_map(|t| of_proc(t, true)).distinct(),
                udp: udp.iter().flat_map(|t| of_proc(t, false)).distinct(),
                own: false,
            });
        }
        let (tcp, udp) = match cfg!(windows) {
            true => {
                let all = output("netstat", &["-an"])?;
                (all.clone(), all)
            }
            false => {
                let of = |p| output("/usr/sbin/netstat", &["-an", "-p", p]);
                (of("tcp")?, of("udp")?)
            }
        };
        let said = Listens {
            tcp: of_netstat(&tcp, "tcp").distinct(),
            udp: of_netstat(&udp, "udp").distinct(),
            own: false,
        };
        // On no machine nobody listens at anything: it was not shown, or not understood.
        if !said.tcp.is_empty() || !said.udp.is_empty() {
            return Some(said);
        }
        let said = lsof(&output(
            "/usr/sbin/lsof",
            &["-nP", "-iTCP", "-iUDP", "-FPn"],
        )?);
        (!said.tcp.is_empty() || !said.udp.is_empty()).then_some(said)
    }

    /// The same, or as it was a moment ago when that is quicker.
    pub(crate) fn lately() -> Option<Listens> {
        static LAST: Mutex<Option<(Instant, Listens)>> = Mutex::new(None);
        let last = crate::lock(&LAST).clone();
        if let Some((_, l)) = last.filter(|(at, _)| at.elapsed() < SERVES) {
            return Some(l);
        }
        let now = Listens::now()?;
        if now.own {
            *crate::lock(&LAST) = Some((Instant::now(), now.clone()));
        }
        Some(now)
    }
}

/// `P<protocol>`, then `n<address>`, which has the other end's too when it is connected.
fn lsof(text: &str) -> Listens {
    let mut said = Listens {
        own: true,
        ..Listens::default()
    };
    let mut udp = false;
    for l in text.lines() {
        match l.split_at_checked(1) {
            Some(("P", protocol)) => udp = protocol == "UDP",
            Some(("n", at)) if !at.contains("->") => {
                let port = at.rsplit_once(':').filter(|(host, _)| is_here(host));
                let port = port.and_then(|(_, p)| p.parse::<u16>().ok());
                match udp {
                    true => said.udp.extend(port),
                    false => said.tcp.extend(port),
                }
            }
            _ => {}
        }
    }
    said
}

/// 127.0.0.1 or `::1`, or every address.
fn is_here(host: &str) -> bool {
    [
        "127.0.0.1",
        "[::1]",
        "::1",
        "*",
        "0.0.0.0",
        "[::]",
        "::ffff:127.0.0.1",
    ]
    .contains(&host)
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        // The app has no console, and Windows would open one on the screen.
        const NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, NO_WINDOW);
    }
    let out = cmd.output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `sl local_address rem_address st …`, in hexadecimal; `0A` is LISTEN.
fn of_proc(text: &str, listens: bool) -> impl Iterator<Item = u16> {
    text.lines().skip(1).filter_map(move |l| {
        let mut words = l.split_whitespace().skip(1);
        let (host, port) = words.next()?.split_once(':')?;
        let state = words.nth(1)?;
        // 127.0.0.1, or it in IPv6, `::1`, and either's every address.
        let here = host.ends_with("0100007F")
            || host == "00000000000000000000000001000000"
            || host.chars().all(|c| c == '0');
        let its = here && (!listens || state == "0A");
        its.then(|| u16::from_str_radix(port, 16).ok()).flatten()
    })
}

/// Rows of `protocol` whose own address is the third word from the protocol on (macOS) or the first (Windows), and whose
/// other one is nobody's. The word for LISTEN is not looked at: Windows translates it, and a port that is only taken is
/// nobody else's either.
fn of_netstat<'a>(text: &'a str, protocol: &'a str) -> impl Iterator<Item = u16> + 'a {
    text.lines().filter_map(move |l| {
        let mut words = l.split_whitespace();
        let its = words.next()?.to_ascii_lowercase();
        if !its.starts_with(protocol) {
            return None;
        }
        // The counts of what waits come between, on a Mac.
        let mut words = words.skip_while(|w| w.chars().all(|c| c.is_ascii_digit()));
        let (own, other) = (words.next()?, words.next()?);
        let nobody = ["*.*", "*:*", "0.0.0.0:0", "[::]:0"].contains(&other);
        let (host, port) = own.rsplit_once([':', '.'])?;
        (nobody && is_here(host))
            .then(|| port.parse().ok())
            .flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(said: impl Iterator<Item = u16>) -> Vec<u16> {
        said.collect()
    }

    #[test]
    fn a_linux_list_says_who_listens() {
        let tcp = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:1538 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 1 1 0
   1: 00000000:0050 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 2 1 0
   2: 0100007F:1539 0100007F:C001 01 00000000:00000000 00:00000000 00000000  1000        0 3 1 0
   3: 3500007F:0035 00000000:0000 0A 00000000:00000000 00:00000000 00000000   101        0 4 1 0
";
        assert_eq!(all(of_proc(tcp, true)), [5432, 80]);
        let six =
            "  sl  local_address                         remote_address                        st
   0: 00000000000000000000000000000000:0BB8 00000000000000000000000000000000:0000 0A 0:0
   1: 0000000000000000FFFF00000100007F:0BB9 00000000000000000000000000000000:0000 0A 0:0
   2: 00000000000000000000000001000000:0BBA 00000000000000000000000000000000:0000 0A 0:0
";
        assert_eq!(all(of_proc(six, true)), [3000, 3001, 3002]);
        let udp = "  sl  local_address rem_address   st
   0: 00000000:14E9 00000000:0000 07 0:0
";
        assert_eq!(all(of_proc(udp, false)), [5353]);
    }

    #[test]
    fn an_lsof_says_who_listens() {
        let text = "p530\nf12\nPTCP\nn198.19.0.1:52586\nf13\nPTCP\nn127.0.0.1:5432\nf14\nPTCP\nn127.0.0.1:5433->127.0.0.1:60000\np531\nf4\nPTCP\nn*:3000\nf5\nPUDP\nn*:5353\nf6\nPUDP\nn*:*\nf7\nPTCP\nn[::1]:7000\n";
        let said = lsof(text);
        assert_eq!(said.tcp.into_iter().collect::<Vec<_>>(), [3000, 5432, 7000]);
        assert_eq!(said.udp.into_iter().collect::<Vec<_>>(), [5353]);
    }

    #[test]
    fn a_netstat_says_who_listens() {
        let mac = "Active Internet connections (including servers)
Proto Recv-Q Send-Q  Local Address          Foreign Address        (state)
tcp4       0      0  127.0.0.1.5432         *.*                    LISTEN
tcp46      0      0  *.3000                 *.*                    LISTEN
tcp4       0      0  127.0.0.1.5433         127.0.0.1.60000        ESTABLISHED
tcp4       0      0  192.168.1.4.5434       *.*                    LISTEN
tcp6       0      0  fe80::1%lo0.5435       *.*                    LISTEN
tcp6       0      0  ::1.5436               *.*                    LISTEN
";
        assert_eq!(all(of_netstat(mac, "tcp")), [5432, 3000, 5436]);
        assert_eq!(all(of_netstat(mac, "udp")), [0; 0]);
        let windows = "
Aktive Verbindungen

  Proto  Lokale Adresse         Remoteadresse          Status
  TCP    0.0.0.0:135            0.0.0.0:0              ABHÖREN
  TCP    127.0.0.1:5432         0.0.0.0:0              ABHÖREN
  TCP    127.0.0.1:5433         127.0.0.1:50000        HERGESTELLT
  TCP    [::]:3000              [::]:0                 ABHÖREN
  UDP    0.0.0.0:5353           *:*
";
        assert_eq!(all(of_netstat(windows, "tcp")), [135, 5432, 3000]);
        assert_eq!(all(of_netstat(windows, "udp")), [5353]);
    }
}
