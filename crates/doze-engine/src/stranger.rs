//! Whether what answered a readiness check is the program that was started, or another that took its port. Between the
//! engine's look at a port and the program's own bind any other can take it, and a connection is answered all the same: the
//! program was called ready, whoever used it talked to the other, and it ended a moment later with "address in use".
//!
//! Another program may also answer rightly: a tunnel, what publishes a container's port, a helper that listens for it. A
//! start is therefore given up only on evidence that it is a stranger, and nobody's name decides it.
//!
//! | Who has the port once the check passes            | Then                                                        |
//! |---------------------------------------------------|-------------------------------------------------------------|
//! | a process of the start's own                      | ready                                                       |
//! | the system does not say                           | ready, as the check says                                    |
//! | nobody any more (another only tried the port)     | waited for, as before the check                             |
//! | another, and the program ends within `STAYS`      | the end of a start whose port is lost: again, on another    |
//! | another for all of `STAYS`, and the program       | [`NotReady::Taken`]: again on another port, when the engine |
//! | listens elsewhere, or the other is doze's own or  | chose this one                                              |
//! | another block's                                   |                                                             |
//! | the same, a second time for one start             | ready, and said: `crate::lost_ports`                        |
//! | another for all of it, and none of these          | ready, and said as a condition (`Other::condition`)         |
//! | the same, and it is one of `FORWARDERS`           | ready at once, and nothing is said                          |

use crate::lost_ports::LostPorts;
use crate::ready::NotReady;
use doze_module_proto::msg::health::Condition;
use doze_module_proto::msg::run::{Process, Ready};
use doze_os::listener::{Started, Whose};
use std::time::{Duration, Instant, SystemTime};

/// How long another program has the port before it is no passing look at it (`ports::free_port` of another doze), and how
/// long the program has to show that it wanted the port itself.
const STAYS: Duration = Duration::from_secs(1);
const AGAIN: Duration = Duration::from_millis(50);

/// The condition's id, and who reports it beside the processes of the plan.
pub(crate) const ID: &str = "port_answered_by_another";
pub(crate) const FROM: &str = "doze's look at its port";

/// The programs that listen on this machine for what runs in a container or a VM, as their files are named: nothing need be
/// said of them. `ssh` is how Lima and Colima do it.
const FORWARDERS: [&str; 13] = [
    "doze-containerd",
    "doze-containers",
    "com.docker.backend",
    "com.docker.vpnkit",
    "vpnkit",
    "docker-proxy",
    "OrbStack Helper",
    "limactl",
    "ssh",
    "gvproxy",
    "rootlessport",
    "slirp4netns",
    "pasta",
];

/// Another program that has the port a program was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Other {
    pub port: u16,
    /// Its name; empty when it is not told.
    pub name: String,
    pub pid: u32,
}

impl std::fmt::Display for Other {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self.name.as_str() {
            "" => "another program",
            name => name,
        };
        write!(f, "{name} (pid {})", self.pid)
    }
}

impl Other {
    /// What is said of `name`, which runs and is ready by the other's answer. `front`: the port it is reached at, where doze
    /// passes connections on to this one.
    pub(crate) fn condition(&self, name: &str, front: Option<u16>) -> Condition {
        let title = format!("port {} is answered by {self}, not by {name}", self.port);
        let passed = front.map(|front| {
            format!(
                "doze passes {front} on to {}, and there {self} answers. ",
                self.port
            )
        });
        let passed = passed.unwrap_or_default();
        Condition::warn(ID, title).detail(format!(
            "{passed}doze waits for {name} at this port, and another program listens there. That is right when it passes \
             connections on to {name}, as a tunnel does. If not, stop it and restart {name}."
        ))
    }
}

/// Who answered.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// The program, as far as anybody can say, or what is known to listen for it.
    Its,
    /// One that is gone: the program is to be waited for.
    Gone,
    /// Another, which may do so for the program.
    Other(Other),
}

/// Which of the ports a program was given its check asks at.
pub(crate) fn asked_at(ready: Option<&Ready>, mut given: impl Iterator<Item = u16>) -> Option<u16> {
    let (Ready::Tcp(at) | Ready::Http(at)) = ready? else {
        return None;
    };
    let host = at.strip_prefix("http://").unwrap_or(at);
    let host = host.split('/').next()?;
    let port: u16 = host.rsplit_once(':')?.1.parse().ok()?;
    given.find(|p| *p == port)
}

/// The check of `p` has passed at `port`, and `trees` are what its start, which `began` then, has started so far: who
/// answered. `lost`: the ports it had before and lost.
pub(crate) async fn answered(
    port: u16,
    p: &Process,
    trees: &[Started],
    (lost, began): (Option<&LostPorts>, SystemTime),
    mut alive: impl FnMut() -> bool,
) -> Result<Answer, NotReady> {
    let since = Instant::now();
    loop {
        let started = trees.to_vec();
        let look = move || doze_os::listener::whose(port, &started);
        let pid = match doze_os::task::blocking(look).await {
            Ok(Whose::Other(pid)) => pid,
            // Nobody there, or one that is not told: the check says which.
            Ok(Whose::Unsaid) => {
                let at = Ready::Tcp(format!("127.0.0.1:{port}"));
                let there = crate::ready::probe(&at, None, None).await?;
                return Ok(if there { Answer::Its } else { Answer::Gone });
            }
            Ok(Whose::Its) | Err(_) => return Ok(Answer::Its),
        };
        let name = program(pid);
        if forwards(&name) {
            return Ok(Answer::Its);
        }
        if !alive() {
            return Err(NotReady::ExitedDuringStartup);
        }
        if since.elapsed() >= STAYS {
            let other = Other { port, name, pid };
            let its = lost.is_some_and(|l| l.again(&other, began));
            let stranger = is_dozes(pid, p) || (!its && listens_elsewhere(port, trees).await);
            return match stranger {
                true => Err(NotReady::Taken(other)),
                false => Ok(Answer::Other(other)),
            };
        }
        tokio::time::sleep(AGAIN).await;
    }
}

/// Whether the program has moved on to another port, as some do when theirs is taken: then it wanted this one itself.
async fn listens_elsewhere(port: u16, trees: &[Started]) -> bool {
    for t in trees {
        let its = crate::porttrap::listening(t.pid).await.unwrap_or_default();
        if !crate::elsewhere::instead_of(port, &its).is_empty() {
            return true;
        }
    }
    false
}

/// Whether `pid` is doze itself, or a program of another block, of this project or any: those listen for nobody else. What
/// was started on the data of `p` is of its own block: a helper that a step left, or a run before this one.
pub(crate) fn is_dozes(pid: u32, p: &Process) -> bool {
    if pid == std::process::id() {
        return true;
    }
    let env = doze_os::identity::environment(pid).unwrap_or_default();
    let get = |name: &str| env.iter().find(|(n, _)| n == name).map(|(_, v)| v);
    let data = get("DATA");
    get(doze_os::identity::TREE_VAR).is_some() && (data.is_none() || data != p.env.get("DATA"))
}

/// Whether a program of this name listens for what runs in a container or a VM.
pub(crate) fn forwards(name: &str) -> bool {
    FORWARDERS.contains(&name)
}

/// The name of `pid`'s program, without its folder; empty when it is not told.
pub(crate) fn program(pid: u32) -> String {
    let args = doze_os::identity::arguments(pid).unwrap_or_default();
    let first = args.first().map(String::as_str).unwrap_or_default();
    // Some write a title over it: `ssh: /Users/you/.lima/… [mux]`.
    let first = first.split(": ").next().unwrap_or(first);
    first.rsplit('/').next().unwrap_or(first).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_check_at_a_port_it_was_given_is_asked_about() {
        let at = |r: Ready| asked_at(Some(&r), [20_001, 20_002].into_iter());
        assert_eq!(at(Ready::Tcp("127.0.0.1:20002".into())), Some(20_002));
        assert_eq!(
            at(Ready::Http("http://127.0.0.1:20001/health?at=a:9".into())),
            Some(20_001)
        );
        assert_eq!(
            at(Ready::Http("http://localhost:20001".into())),
            Some(20_001)
        );
        assert_eq!(at(Ready::Tcp("127.0.0.1:5432".into())), None);
        assert_eq!(at(Ready::LogLine(":20001".into())), None);
        assert_eq!(asked_at(None, [20_001].into_iter()), None);
    }
}
