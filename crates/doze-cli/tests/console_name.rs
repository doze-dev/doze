//! A service whose port is not http and whose web page is beside it (`console = "http://127.0.0.1:8025"`), on the real
//! daemon in a zone of its own: its plain name leads to the page, which is what Open opens, and its port stays what it
//! was. The page wakes it as its port does. A console on another host is never fetched, and with names off Open opens
//! the console's own URL.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)] // test code

use doze_daemon::ctl::{self, RunDir};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Set for this program when it is the service of the stack: the port of its page.
const PAGE: &str = "CONSOLE_NAME_PAGE";
/// The service's own test, which the stack runs this program for.
const SERVICE: &str = "the_service";
const GREETING: &str = "220 mail ready";

/// Not a test when it runs by itself: the mail server that the stack below starts. Its port greets as SMTP does; its
/// page opens a moment later, when doze has already found it ready.
#[test]
fn the_service() {
    let Ok(page) = std::env::var(PAGE) else {
        return;
    };
    let port: u16 = std::env::var("PORT").unwrap().parse().unwrap();
    let mail = TcpListener::bind(("127.0.0.1", port)).unwrap();
    std::thread::spawn(move || {
        for client in mail.incoming() {
            let _ = client
                .unwrap()
                .write_all(format!("{GREETING}\r\n").as_bytes());
        }
    });
    std::thread::sleep(Duration::from_millis(700));
    let page: u16 = page.parse().unwrap();
    for client in TcpListener::bind(("127.0.0.1", page)).unwrap().incoming() {
        let mut client = client.unwrap();
        let mut lines = BufReader::new(client.try_clone().unwrap()).lines();
        let asked = lines.next().and_then(Result::ok).unwrap_or_default();
        while lines.next().is_some_and(|l| l.is_ok_and(|l| !l.is_empty())) {}
        let says = format!("the inbox, asked {asked}");
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{says}",
            says.len()
        );
        let _ = client.write_all(head.as_bytes());
    }
}

struct Stack {
    root: PathBuf,
    run: RunDir,
    front: u16,
}

impl Drop for Stack {
    fn drop(&mut self) {
        let _ = ctl::stop(&self.run);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn free_tcp() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

/// A service that is this program, its port at `port`, its page really at `page`, and `console` as its block says.
fn service(name: &str, port: u16, page: u16, console: &str) -> String {
    let me = std::env::current_exe().unwrap();
    format!(
        "service \"{name}\" {{\n  run  = \"exec '{}' {SERVICE} --exact --nocapture\"\n  port = {port}\n{console}  env  \
         = {{ {PAGE} = \"{page}\" }}\n}}\n",
        me.display()
    )
}

/// The daemon of the stack "post" with `blocks`, everything of it asleep.
fn up(test: &str, names: bool, blocks: &str) -> Stack {
    let root = std::env::temp_dir().join(format!("dzcn-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let project = root.join("p");
    std::fs::create_dir_all(&project).unwrap();
    let data = root.join("d");
    let hcl = format!(
        "stack = \"post\"\ndata_dir = \"{}\"\n\ndefaults {{\n  names = {names}\n}}\n\n{blocks}",
        data.display()
    );
    std::fs::write(project.join("doze.hcl"), hcl).unwrap();
    let s = Stack {
        run: RunDir::of(&data),
        front: free_tcp(),
        root,
    };
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_doze"))
        .args(["__daemon", "--config"])
        .arg(project.join("doze.hcl"))
        .env("DOZE_HOME", s.root.join("h"))
        .env("DOZE_ZONE_RESOLVER", format!("127.0.0.1:{}", free_tcp()))
        .env("DOZE_ZONE_INGRESS", format!("127.0.0.1:{}", s.front))
        .env("DOZE_ZONE_INGRESS_TLS", format!("127.0.0.1:{}", free_tcp()))
        .env_remove("DOZE_ZONE")
        .stderr(std::fs::File::create(s.root.join("daemon.log")).unwrap())
        .spawn()
        .unwrap();
    // Reaped as it exits: an exited child not yet waited for still counts as alive.
    std::thread::spawn(move || child.wait());
    let reg = doze_names::Registry::open(&s.root.join("h"), "test");
    let t = Instant::now();
    while !ctl::running(&s.run) || (names && reg.ingress_holder().is_none()) {
        assert!(t.elapsed() < Duration::from_secs(20), "up\n{}", s.log());
        std::thread::sleep(Duration::from_millis(50));
    }
    s
}

impl Stack {
    fn log(&self) -> String {
        std::fs::read_to_string(self.root.join("daemon.log")).unwrap_or_default()
    }

    /// `name` as the daemon's status op says it.
    fn view(&self, name: &str) -> Value {
        let mut w = doze_os::local::LocalStream::connect(&self.run.socket()).unwrap();
        w.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut r = BufReader::new(w.try_clone().unwrap());
        w.write_all(
            b"{\"hello\":{\"proto\":2,\"client\":\"test\"}}\n{\"id\":1,\"op\":\"status\"}\n",
        )
        .unwrap();
        let mut answer = String::new();
        r.read_line(&mut answer).unwrap();
        answer.clear();
        r.read_line(&mut answer).unwrap();
        let v: Value = serde_json::from_str(&answer).unwrap();
        let all = v["response"]["instances"].as_array().unwrap();
        all.iter().find(|i| i["name"] == name).cloned().unwrap()
    }

    fn open_url(&self, name: &str) -> String {
        self.view(name)["open_url"].as_str().unwrap_or("").into()
    }

    /// `name` as `doze --json status` says it once its daemon is stopped.
    fn stopped(&self, name: &str) -> Value {
        assert_eq!(ctl::stop(&self.run), Ok(true));
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_doze"))
            .args(["--json", "status"])
            .current_dir(self.root.join("p"))
            .env("DOZE_HOME", self.root.join("h"))
            .env_remove("DOZE_ZONE")
            .output()
            .unwrap();
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        let all = v["data"]["services"].as_array().unwrap();
        all.iter().find(|i| i["name"] == name).cloned().unwrap()
    }

    /// What the front door answers for `path` of `host`.
    fn get(&self, host: &str, path: &str) -> String {
        let ask = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        said(([127, 0, 0, 1], self.front).into(), &ask)
    }
}

/// All that a server at `to` says to `ask`.
fn said(to: SocketAddr, ask: &str) -> String {
    let mut s = TcpStream::connect_timeout(&to, Duration::from_secs(5)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    s.write_all(ask.as_bytes()).unwrap();
    let mut all = Vec::new();
    let _ = s.read_to_end(&mut all);
    String::from_utf8_lossy(&all).into_owned()
}

#[test]
fn the_plain_name_is_the_console_and_the_port_stays_what_it_was() {
    let (port, page, plain) = (free_tcp(), free_tcp(), free_tcp());
    let blocks = [
        service(
            "mail",
            port,
            page,
            &format!("  console = \"http://127.0.0.1:{page}/inbox\"\n"),
        ),
        service("plain", plain, free_tcp(), ""),
    ];
    let s = up("on", true, &blocks.concat());
    let host = "mail.post.doze";
    let open = format!("http://{host}:{}/inbox", s.front);
    let v = s.view("mail");
    assert_eq!(v["open_url"], open, "{v}\n{}", s.log());
    assert_eq!(v["address"], format!("{host}:{port}"), "{v}");
    assert!(v["pid"].as_i64().unwrap_or(0) == 0, "asleep: {v}");

    // The page wakes it, and answers the first time although it opens after the port.
    let got = s.get(host, "/inbox");
    assert!(
        got.starts_with("HTTP/1.1 200") && got.ends_with("the inbox, asked GET /inbox HTTP/1.1"),
        "{got}\n{}",
        s.log()
    );
    assert!(s.view("mail")["pid"].as_i64().unwrap_or(0) > 0);

    // The name's port is the mail server's, as before.
    let ip = doze_names::Registry::open(&s.root.join("h"), "test")
        .resolve(host)
        .unwrap();
    let greeted = said((ip, port).into(), "");
    assert!(greeted.starts_with(GREETING), "{greeted}");

    // One that names no console: the name leads to its port, whatever that speaks.
    let host = "plain.post.doze";
    assert_eq!(s.open_url("plain"), format!("http://{host}:{}", s.front));
    let got = s.get(host, "/");
    assert!(
        got.contains(&format!(":{plain}, which did not answer")),
        "{got}"
    );

    // Down, nobody holds the front door: the page's name still, never the mail port.
    let v = s.stopped("mail");
    assert_eq!(
        v["openUrl"],
        format!("http://{host}:{page}/inbox", host = "mail.post.doze"),
        "{v}"
    );
}

#[test]
fn a_console_on_another_host_is_never_fetched() {
    let (port, page) = (free_tcp(), free_tcp());
    // The same machine by a name that is not a loopback address: nothing says it is, so doze does not go there.
    let console = format!("  console = \"http://console.example.com:{page}\"\n");
    let s = up("away", true, &service("mail", port, page, &console));
    assert_eq!(
        s.open_url("mail"),
        format!("http://mail.post.doze:{}", s.front)
    );
    let got = s.get("mail.post.doze", "/");
    assert!(
        got.contains(&format!(":{port}, which did not answer")),
        "{got}"
    );
}

#[test]
fn with_names_off_open_opens_the_consoles_own_url() {
    let (port, page) = (free_tcp(), free_tcp());
    let console = format!("http://127.0.0.1:{page}/inbox");
    let block = service("mail", port, page, &format!("  console = \"{console}\"\n"));
    let s = up("off", false, &block);
    assert_eq!(s.open_url("mail"), console);
    // Its port wakes it; the page is the program's own port, which doze does not take.
    let greeted = said(([127, 0, 0, 1], port).into(), "");
    assert!(greeted.starts_with(GREETING), "{greeted}\n{}", s.log());
    let t = Instant::now();
    while TcpStream::connect(("127.0.0.1", page)).is_err() {
        assert!(t.elapsed() < Duration::from_secs(10), "{}", s.log());
        std::thread::sleep(Duration::from_millis(50));
    }
    let v = s.stopped("mail");
    assert_eq!(v["openUrl"], console, "{v}");
}
