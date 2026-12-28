//! A web server that asks for the front door's own port (`port = 80`, moved here to a free one) on the real daemon, in a
//! zone of its own: it is reached at its name, on that port, whether the front door was there before it or not; what
//! `status` says is where it answers; and the front door keeps its port for every other name.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)] // test code

#[path = "support/ended.rs"]
mod ended;
#[path = "support/program.rs"]
mod program;

use doze_daemon::ctl::{self, RunDir};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Set for this program when it is the app of the stack.
const SERVES: &str = "FRONT_DOOR_PORT_SERVES";
/// The app's own test, which the stack runs this program for.
const APP: &str = "the_app";

/// A doze home, with the ports of its zone, and the stacks that were started in it.
struct Zone {
    root: PathBuf,
    front: u16,
    resolver: u16,
    tls: u16,
    stacks: Vec<RunDir>,
}

impl Drop for Zone {
    fn drop(&mut self) {
        for run in &self.stacks {
            let _ = ended::stop(run);
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Not a test when it runs by itself: the web server that the stack below starts, answering with its name.
#[test]
fn the_app() {
    let Ok(says) = std::env::var(SERVES) else {
        return;
    };
    let port: u16 = std::env::var("PORT").unwrap().parse().unwrap();
    for client in TcpListener::bind(("127.0.0.1", port)).unwrap().incoming() {
        let mut client = client.unwrap();
        let mut lines = BufReader::new(client.try_clone().unwrap()).lines();
        while lines.next().is_some_and(|l| l.is_ok_and(|l| !l.is_empty())) {}
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{says}",
            says.len()
        );
        let _ = client.write_all(head.as_bytes());
    }
}

/// `GET /` of `host` at `to`: the whole answer, or why there is none.
fn get(to: SocketAddr, host: &str) -> Result<String, std::io::Error> {
    let mut s = TcpStream::connect_timeout(&to, Duration::from_secs(5))?;
    s.set_read_timeout(Some(Duration::from_secs(20)))?;
    s.write_all(format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes())?;
    let mut all = String::new();
    s.read_to_string(&mut all)?;
    Ok(all)
}

fn ask(run: &RunDir, line: &str) -> serde_json::Value {
    let mut w = doze_os::local::LocalStream::connect(&run.socket()).unwrap();
    w.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut r = BufReader::new(w.try_clone().unwrap());
    let mut answer = || {
        let mut l = String::new();
        r.read_line(&mut l).unwrap();
        serde_json::from_str(&l).unwrap_or_default()
    };
    w.write_all(b"{\"hello\":{\"proto\":2,\"client\":\"test\"}}\n")
        .unwrap();
    let _: serde_json::Value = answer();
    w.write_all(format!("{line}\n").as_bytes()).unwrap();
    answer()
}

fn free_tcp() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

fn app(name: &str, port: u16) -> String {
    let me = std::env::current_exe().unwrap();
    format!(
        "app \"{name}\" {{\n  run  = \"exec '{}' {APP} --exact --nocapture\"\n  port = {port}\n  env  = {{ {SERVES} = \
         \"this is {name}\" }}\n}}\n",
        me.display()
    )
}

impl Zone {
    fn new() -> Zone {
        let root = std::env::temp_dir().join(format!("dzf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Zone {
            root,
            front: free_tcp(),
            resolver: free_tcp(),
            tls: free_tcp(),
            stacks: Vec::new(),
        }
    }

    fn log(&self, stack: &str) -> PathBuf {
        self.root.join(format!("{stack}.log"))
    }

    /// The daemon of `stack`, whose app `name` has the front door's port.
    fn up(&mut self, stack: &str, name: &str) -> RunDir {
        let project = self.root.join(stack);
        std::fs::create_dir_all(&project).unwrap();
        let data = self.root.join(format!("{stack}.d"));
        let hcl = format!(
            "stack = \"{stack}\"\ndata_dir = \"{}\"\n\ndefaults {{\n  names = true\n}}\n\n{}",
            data.display(),
            app(name, self.front)
        );
        std::fs::write(project.join("doze.hcl"), hcl).unwrap();
        let run = RunDir::of(&data);
        let mut child = program::doze(&self.root.join("h"))
            .args(["__daemon", "--config"])
            .arg(project.join("doze.hcl"))
            .env("DOZE_ZONE_RESOLVER", format!("127.0.0.1:{}", self.resolver))
            .env("DOZE_ZONE_INGRESS", format!("0.0.0.0:{}", self.front))
            .env("DOZE_ZONE_INGRESS_TLS", format!("127.0.0.1:{}", self.tls))
            .env("DOZE_ZONE", "on")
            .stderr(std::fs::File::create(self.log(stack)).unwrap())
            .spawn()
            .unwrap();
        // Reaped as it exits: an exited child not yet waited for still counts as alive.
        std::thread::spawn(move || child.wait());
        self.stacks.push(run.clone());
        wait("the daemon serves", &self.log(stack), || ctl::running(&run));
        run
    }
}

fn wait(what: &str, log: &Path, mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        let said = std::fs::read_to_string(log).unwrap_or_default();
        assert!(t.elapsed() < Duration::from_secs(20), "{what}\n{said}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_web_server_on_the_front_doors_port_is_reached_at_its_name() {
    let mut zone = Zone::new();
    let front = zone.front;
    // The first is bound before there is a front door; the other stack's while it is there.
    let first = zone.up("door", "web");
    let reg = doze_names::Registry::open(&zone.root.join("h"), "test");
    wait("the front door has its port", &zone.log("door"), || {
        reg.ingress_holder().is_some()
    });
    let second = zone.up("yard", "late");
    for (run, stack, name) in [(first, "door", "web"), (second, "yard", "late")] {
        let status = ask(&run, r#"{"id":1,"op":"status"}"#);
        let host = format!("{name}.{stack}.doze");
        let ip = reg.resolve(&host).expect("it has a name");
        // As a browser asks for it: the name's address, and the port.
        let said = get((ip, front).into(), &format!("{host}:{front}")).unwrap();
        assert!(said.ends_with(&format!("this is {name}")), "{host}: {said}");
        let v = status["response"]["instances"].as_array().unwrap();
        let v = v.iter().find(|i| i["name"] == name).unwrap();
        assert_eq!(v["address"], format!("{host}:{front}"), "{v}");
        assert_eq!(v["url"], format!("http://{host}:{front}"), "{v}");
        // 127.0.0.1 has the front door on that port, which knows it by no name.
        assert_eq!(v["name_only"], true, "{v}");
        assert!(
            v["localhost"].as_str().unwrap_or_default().is_empty(),
            "{v}"
        );
        let at_localhost = get((Ipv4Addr::LOCALHOST, front).into(), "127.0.0.1").unwrap();
        assert!(!at_localhost.contains("this is"), "{at_localhost}");
    }
}
