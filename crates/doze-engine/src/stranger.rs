//! Whether what answered a readiness check is the program that was started, or another that took its port. Between the
//! engine's look at a port and the program's own bind any other can take it, and a connection is answered all the same: the
//! program was called ready, whoever used it talked to the other, and it ended a moment later with "address in use".
//!
//! | Who has the port once the check passes           | Then                                                         |
//! |--------------------------------------------------|--------------------------------------------------------------|
//! | a process of the program's own                   | ready                                                        |
//! | the system does not say                          | ready, as the check says                                     |
//! | what forwards ports for a container engine       | ready: a run line that starts a container (`docker run -p`)  |
//! | nobody any more (another only tried the port)    | waited for, as before the check                              |
//! | another program, for less than [`STAYS`]         | looked at again                                              |
//! | another program, and it stays                    | [`NotReady::Taken`]: started again on another port, when the |
//! |                                                  | engine chose this one                                        |

use crate::ready::NotReady;
use doze_module_proto::msg::run::Ready;
use doze_os::listener::{Started, Whose};
use std::time::{Duration, Instant};

/// How long another program has the port before it is no passing look at it (`ports::free_port` of another doze).
const STAYS: Duration = Duration::from_secs(1);
const AGAIN: Duration = Duration::from_millis(50);

/// The programs that listen on this machine for what runs in a container or a VM, as their files are named. `ssh` is how Lima
/// and Colima do it.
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

/// The check of a program has passed at `port`, and `trees` are what its start has started so far: `Ok(true)`, it was the program that answered (or nobody
/// can say); `Ok(false)`, whoever answered is gone, and it is to be waited for.
pub(crate) async fn answered(
    port: u16,
    trees: &[Started],
    mut alive: impl FnMut() -> bool,
) -> Result<bool, NotReady> {
    let since = Instant::now();
    loop {
        let started = trees.to_vec();
        let look = move || doze_os::listener::whose(port, &started);
        let by = match doze_os::task::blocking(look).await {
            Ok(Whose::Other(pid)) => pid,
            // Nobody there, or one that is not told: the check says which.
            Ok(Whose::Unsaid) => {
                let at = Ready::Tcp(format!("127.0.0.1:{port}"));
                return crate::ready::probe(&at, None, None).await;
            }
            Ok(Whose::Its) | Err(_) => return Ok(true),
        };
        let name = program(by);
        if FORWARDERS.contains(&name.as_str()) {
            return Ok(true);
        }
        if !alive() {
            return Err(NotReady::ExitedDuringStartup);
        }
        if since.elapsed() >= STAYS {
            return Err(NotReady::Taken {
                port,
                name,
                pid: by,
            });
        }
        tokio::time::sleep(AGAIN).await;
    }
}

/// The name of `pid`'s program, without its folder; empty when it is not told.
fn program(pid: u32) -> String {
    let args = doze_os::identity::arguments(pid).unwrap_or_default();
    let first = args.first().map(String::as_str).unwrap_or_default();
    // sshd and others write a title over it: `ssh: /Users/you/.lima/… [mux]`.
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
