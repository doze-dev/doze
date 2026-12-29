//! `doctor`'s real tests: a pull, a name lookup in a container, a published port that answers on this machine.
//! The engine is woken first (a wake that fails is said, and the tests end there). Each test removes what it made;
//! each says what failed in the engine's words.

use super::Run;
use crate::place::{Conn, Place};
use doze_containers_client::Fault;
use doze_containers_client::control::{
    Answer, ContainerPhase, Create, Event, EventKind, Op, PullProgress, Sleep,
};
use doze_containers_view::doctor::{self, Check};
use std::io::{ErrorKind, Read as _, Write as _};
use std::time::{Duration, Instant};

/// The image the real tests pull and run: small, with `nslookup` and `httpd`.
const IMAGE: &str = "busybox:1.37";
/// The name a container looks up: the registry every pull needs.
const LOOKUP: &str = "registry-1.docker.io";

/// The real tests, on one connection, which names itself `doctor`: the wake they cause is said as the doctor's.
pub(crate) fn live(x: &Run<'_, '_>, place: &Place) -> Vec<Check> {
    let mut conn = match Conn::open_as(x, place, "doctor") {
        Ok(c) => c,
        Err(d) => return asleep(&d.message),
    };
    if let Err(why) = ask(&mut conn, Op::EngineWake, WAKES) {
        return asleep(&why);
    }
    let mut out = Vec::new();
    let pulled = pull(&mut conn);
    out.push(doctor::pull(
        IMAGE,
        pulled.as_ref().map_err(String::as_str).copied(),
    ));
    if pulled.is_err() {
        out.push(doctor::not_tested("they run the image that was not pulled"));
        return out;
    }
    let pid = std::process::id();
    let looked = run_to_exit(
        &mut conn,
        &format!("doze-doctor-dns-{pid}"),
        &["nslookup", LOOKUP],
    );
    out.push(doctor::name_lookup(
        LOOKUP,
        looked.as_ref().map_err(String::as_str).copied(),
    ));
    let port = free_port();
    let answered = match port {
        Some(p) => published(&mut conn, pid, p),
        None => Err("no free port on this machine".to_owned()),
    };
    out.push(doctor::published_port(
        port,
        answered.as_ref().map_err(String::as_str).copied(),
    ));
    out
}

/// How long the pull of a small image may take.
const PULLS: Duration = Duration::from_secs(120);
/// How long the engine may take to wake.
const WAKES: Duration = Duration::from_secs(60);
/// How long it may take for one step of a test.
const STEP: Duration = Duration::from_secs(20);

/// What the engine says to `op`, which has `limit` for it: the doctor is asked about an engine that hangs.
fn ask(conn: &mut Conn, op: Op, limit: Duration) -> Result<Answer, String> {
    if conn.0.is_lost() {
        return Err("the engine did not answer before".to_owned());
    }
    match conn.call_within(op, limit) {
        Some(answer) => answer.map_err(said),
        None => Err(format!(
            "the engine did not answer in {} s: the machine its containers run in may hang",
            limit.as_secs()
        )),
    }
}

/// The engine did not wake: nothing else could be tested.
fn asleep(why: &str) -> Vec<Check> {
    vec![
        doctor::wake_failed(why),
        doctor::not_tested("the engine did not wake"),
    ]
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Pulls the image; how long it took.
fn pull(conn: &mut Conn) -> Result<u64, String> {
    let started = Instant::now();
    let mut ready = false;
    // In all: the image is a few MB.
    conn.0.give_up_at(started + PULLS);
    conn.0
        .stream(
            Op::ImagePull {
                reference: IMAGE.into(),
                platform: None,
            },
            |e: Event| {
                if let EventKind::Pull(PullProgress::Ready(_)) = e.kind {
                    ready = true;
                }
                true
            },
        )
        .map_err(|f| f.message)?;
    if !ready {
        return Err("the pull ended without the image".into());
    }
    Ok(ms(started.elapsed()))
}

fn create(
    conn: &mut Conn,
    name: &str,
    argv: &[&str],
    ports: Vec<doze_runspec::PortMapping>,
) -> Result<(), String> {
    remove(conn, name);
    let request = doze_runspec::ContainerRequest {
        command: Some(argv.iter().map(|s| (*s).to_owned()).collect()),
        ports,
        ..Default::default()
    };
    let make = Op::ContainerCreate(Box::new(Create {
        name: Some(name.into()),
        image: IMAGE.into(),
        request,
        sleep: Sleep::Never,
        stack: None,
        auto_remove: false,
    }));
    ask(conn, make, STEP)?;
    let start = Op::ContainerStart {
        container: name.into(),
    };
    ask(conn, start, STEP).map(drop)
}

/// A refusal in the engine's words, with what it says to do about it.
fn said(f: Fault) -> String {
    match f.hint {
        Some(hint) => format!("{} · {hint}", f.message),
        None => f.message,
    }
}

fn remove(conn: &mut Conn, name: &str) {
    let gone = Op::ContainerRemove {
        container: name.into(),
        force: true,
        volumes: true,
    };
    let _ = ask(conn, gone, STEP);
}

/// Runs `argv` in a new container and gives its exit code (at most 30 s), removing it after.
fn run_to_exit(conn: &mut Conn, name: &str, argv: &[&str]) -> Result<i32, String> {
    create(conn, name, argv, Vec::new())?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let code = loop {
        let look = Op::ContainerInspect {
            container: name.into(),
        };
        match ask(conn, look, STEP) {
            Ok(Answer::Container(c)) if c.phase == ContainerPhase::Exited => {
                break Ok(c.exit_code.unwrap_or(-1));
            }
            Ok(_) => {}
            Err(why) => break Err(why),
        }
        if Instant::now() > deadline {
            break Err(format!("{} did not finish in 30 s", argv.join(" ")));
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    remove(conn, name);
    code
}

/// A free port on this machine, as the system hands one out.
fn free_port() -> Option<u16> {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .ok()?
        .local_addr()
        .ok()
        .map(|a| a.port())
}

/// A web server in a container, published on `port`, answering a request from this machine (at most 20 s): how
/// long until it answered.
fn published(conn: &mut Conn, pid: u32, port: u16) -> Result<u64, String> {
    let name = format!("doze-doctor-port-{pid}");
    let mapping = doze_runspec::PortMapping {
        host_ip: None,
        host_port: doze_runspec::HostPort::Fixed(port),
        container_port: 8080,
        protocol: doze_runspec::Protocol::Tcp,
    };
    create(
        conn,
        &name,
        &["httpd", "-f", "-p", "8080", "-h", "/etc"],
        vec![mapping],
    )?;
    let started = Instant::now();
    let deadline = started + Duration::from_secs(20);
    let answer = loop {
        match answers(port) {
            Ok(head) if head.starts_with("HTTP/1.") && head.contains(" 200") => break Ok(()),
            Ok(head) => break Err(format!("it answered {head:?}")),
            Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => break Err(format!("nothing answered in 20 s ({e})")),
        }
    };
    remove(conn, &name);
    answer.map(|()| ms(started.elapsed()))
}

/// Reads from `s` wait at most `limit`. macOS refuses that once the other side has closed; what it had said is still
/// there to be read then, and there is nothing to wait for.
fn reads_within(s: &std::net::TcpStream, limit: Duration) -> std::io::Result<()> {
    match s.set_read_timeout(Some(limit)) {
        Err(e) if cfg!(target_os = "macos") && e.kind() == ErrorKind::InvalidInput => Ok(()),
        set => set,
    }
}

fn answers(port: u16) -> std::io::Result<String> {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port))?;
    reads_within(&s, Duration::from_secs(5))?;
    s.write_all(b"GET /hostname HTTP/1.0\r\n\r\n")?;
    let mut head = vec![0u8; 64];
    let n = s.read(&mut head)?;
    if n == 0 {
        return Err(std::io::Error::other("closed"));
    }
    Ok(String::from_utf8_lossy(head.get(..n).unwrap_or_default())
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn what_was_said_before_the_other_side_closed_is_read() {
        let server = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut s = std::net::TcpStream::connect(server.local_addr().unwrap()).unwrap();
        // It asks first, so that the server closes in full once it has read that.
        s.write_all(b"?").unwrap();
        s.shutdown(std::net::Shutdown::Write).unwrap();
        let (mut theirs, _) = server.accept().unwrap();
        theirs.read_to_end(&mut Vec::new()).unwrap();
        theirs.write_all(b"HTTP/1.0 200 OK").unwrap();
        drop(theirs);
        std::thread::sleep(Duration::from_millis(100));
        reads_within(&s, Duration::from_secs(5)).unwrap();
        let mut said = String::new();
        s.read_to_string(&mut said).unwrap();
        assert_eq!(said, "HTTP/1.0 200 OK");
    }
}
