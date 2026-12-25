//! One address, one owner, across the surfaces: a real daemon with names on, in a zone of its own (its home, DNS and
//! front-door addresses), so nothing of the machine's zone is touched. Through up, a crash, `doze off`, something else
//! holding the front door, that program letting go, and down, the address and the URL Open opens are the same in the
//! daemon's view (what the app's pages, the Library and the menu read), in its pushed `instances` frames, in
//! `doze --json status` and in the `doze status` table (which the live view `status -w` draws). The app's surfaces
//! over a view are held to the view in doze-desk (`tests/one_address.rs`).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)] // test code

use doze_daemon::ctl::{self, RunDir};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A connection to the daemon, past its hello.
fn open(
    sock: &Path,
) -> (
    BufReader<doze_os::local::LocalStream>,
    doze_os::local::LocalStream,
) {
    let w = doze_os::local::LocalStream::connect(sock).unwrap();
    w.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let mut r = BufReader::new(w.try_clone().unwrap());
    let mut w = w;
    w.write_all(b"{\"hello\":{\"proto\":2,\"client\":\"test\"}}\n")
        .unwrap();
    let mut hello = String::new();
    r.read_line(&mut hello).unwrap();
    (r, w)
}

fn line(r: &mut BufReader<doze_os::local::LocalStream>) -> Value {
    let mut s = String::new();
    r.read_line(&mut s).unwrap();
    serde_json::from_str(&s).unwrap()
}

fn free_tcp() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn free_udp() -> String {
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string()
}

fn wait(what: &str, within: Duration, mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < within, "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

struct Stack {
    project: PathBuf,
    home: PathBuf,
    run: RunDir,
}

impl Stack {
    fn doze(&self, args: &[&str]) -> String {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_doze"))
            .args(args)
            .current_dir(&self.project)
            .env("DOZE_HOME", &self.home)
            .env("NO_COLOR", "1")
            .env_remove("DOZE_ZONE")
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// `name` as `doze --json status` lists it.
    fn json(&self, name: &str) -> Value {
        let v: Value = serde_json::from_str(&self.doze(&["--json", "status"])).unwrap();
        v["data"]["services"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .cloned()
            .unwrap_or_else(|| panic!("{name} in {v}"))
    }

    /// `name` as the daemon's status op says it (the view every page of the app reads).
    fn view(&self, name: &str) -> Value {
        let (mut r, mut w) = open(&self.run.socket());
        w.write_all(b"{\"id\":1,\"op\":\"status\"}\n").unwrap();
        let v = line(&mut r);
        v["response"]["instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == name)
            .cloned()
            .unwrap()
    }

    /// Every surface agrees on `name`'s address and URL, and they are `address` and `open`.
    fn agree(&self, name: &str, address: &str, open: &str, when: &str) {
        let v = self.view(name);
        assert_eq!(
            (
                v["address"].as_str().unwrap_or(""),
                v["open_url"].as_str().unwrap_or("")
            ),
            (address, open),
            "{when}: the daemon's view {v}"
        );
        let j = self.json(name);
        assert_eq!(
            (
                j["address"].as_str().unwrap_or(""),
                j["openUrl"].as_str().unwrap_or("")
            ),
            (address, open),
            "{when}: doze --json status {j}"
        );
        let table = self.doze(&["status"]);
        let row = table
            .lines()
            .find(|l| l.split_whitespace().nth(1) == Some(name))
            .unwrap_or_else(|| panic!("{when}: {name} in\n{table}"));
        assert!(
            row.contains(address),
            "{when}: the table says\n{row}\nnot {address}"
        );
    }
}

/// A stack of two apps with names on, its daemon started in a zone of its own while something that is not doze holds
/// its front door: the stack, the daemon's waiter, the front door's port and the squatter on it, and the apps' ports.
struct Started {
    s: Stack,
    reaped: std::thread::JoinHandle<std::io::Result<std::process::ExitStatus>>,
    front: u16,
    squatter: TcpListener,
    ports: (u16, u16),
}

fn start(root: &Path) -> Started {
    let (project, data, home) = (root.join("p"), root.join("d"), root.join("h"));
    std::fs::create_dir_all(&project).unwrap();
    let (port, bad) = (free_tcp(), free_tcp());
    let hcl = format!(
        "stack = \"onea\"\ndata_dir = \"{}\"\n\ndefaults {{\n  names = true\n}}\n\napp \"api\" {{\n  run  = \"exec sleep 600\"\n  port = {port}\n}}\n\napp \"bad\" {{\n  run  = \"exit 3\"\n  port = {bad}\n}}\n",
        data.display(),
    );
    std::fs::write(project.join("doze.hcl"), hcl).unwrap();
    let dns = free_udp();
    let (front, front_tls) = (free_tcp(), free_tcp());
    let squatter = TcpListener::bind(("127.0.0.1", front)).unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_doze"))
        .args(["__daemon", "--config"])
        .arg(project.join("doze.hcl"))
        .env("DOZE_HOME", &home)
        .env("DOZE_ZONE_RESOLVER", &dns)
        .env("DOZE_ZONE_INGRESS", format!("127.0.0.1:{front}"))
        .env("DOZE_ZONE_INGRESS_TLS", format!("127.0.0.1:{front_tls}"))
        .env_remove("DOZE_ZONE")
        .stderr(std::fs::File::create(root.join("daemon.log")).unwrap())
        .spawn()
        .unwrap();
    let reaped = std::thread::spawn(move || child.wait());
    let s = Stack {
        project,
        home,
        run: RunDir::of(&data),
    };
    wait("the daemon serves", Duration::from_secs(15), || {
        ctl::running(&s.run)
    });
    Started {
        s,
        reaped,
        front,
        squatter,
        ports: (port, bad),
    }
}

/// Lets the squatter go and waits for an `instances` frame that says `name` opens at `want`.
fn pushed(s: &Stack, squatter: TcpListener, name: &str, want: &str) {
    let (mut frames, mut w) = open(&s.run.socket());
    w.write_all(b"{\"id\":9,\"op\":\"subscribe\",\"topics\":[\"instances\"]}\n")
        .unwrap();
    drop(squatter);
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(40) {
        // A read that times out is not the end: the front door retries its bind on a timer where nothing is watched.
        let mut s = String::new();
        if frames.read_line(&mut s).is_err() {
            continue;
        }
        let f: Value = serde_json::from_str(&s).unwrap_or_default();
        if f["instances"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|i| i["name"] == name && i["open_url"] == want)
        {
            return;
        }
    }
    panic!("no instances frame said {want}");
}

#[test]
fn every_surface_says_the_same_address_through_up_crash_off_a_taken_front_door_and_down() {
    if !Path::new("/bin/sh").exists() || cfg!(windows) {
        return;
    }
    let root = Temp(std::env::temp_dir().join(format!("dz1a-{}", std::process::id())));
    let Started {
        s,
        reaped,
        front,
        squatter,
        ports: (port, bad),
    } = start(&root.0);
    let (api, api_at) = ("api.onea.doze", format!("api.onea.doze:{port}"));
    // Up, the front door someone else's: the URL carries the app's port (the registry's word, not the plan's).
    let taken = format!("http://{api}:{port}");
    s.agree("api", &api_at, &taken, "up, front door taken");
    let bad_at = format!("bad.onea.doze:{bad}");
    let bad_open = format!("http://bad.onea.doze:{bad}");
    s.agree("bad", &bad_at, &bad_open, "up, asleep");

    // That program lets go: the daemon takes the front door, and the URL it pushes moves with it, though no instance
    // changed.
    let want = format!("http://{api}:{front}");
    pushed(&s, squatter, "api", &want);
    s.agree("api", &api_at, &want, "the front door doze's");

    // A crash: the address does not move.
    let at = s.view("bad")["endpoint"].as_str().unwrap().parse().unwrap();
    // One that does not get there wakes nothing: this machine may have no local port left for a moment.
    let since = Instant::now();
    while let Err(e) = std::net::TcpStream::connect_timeout(&at, Duration::from_secs(2)) {
        assert!(
            since.elapsed() < Duration::from_secs(40),
            "no connection to bad: {e}"
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    wait("bad fails", Duration::from_secs(20), || {
        matches!(s.view("bad")["state"].as_str(), Some("crashing" | "failed"))
    });
    let bad_open = format!("http://bad.onea.doze:{front}");
    s.agree("bad", &bad_at, &bad_open, "crashed");

    // Off: the same.
    s.doze(&["off", "api"]);
    wait("api off", Duration::from_secs(10), || {
        s.view("api")["disabled"] == true
    });
    s.agree("api", &api_at, &want, "off");

    // Down: `doze status` says what the next up will, by the daemon's own rules, with nobody on the front door.
    assert_eq!(ctl::stop(&s.run), Ok(true));
    let _ = reaped.join();
    let j = s.json("api");
    let got = (j["address"].as_str(), j["openUrl"].as_str());
    assert_eq!(
        got,
        (Some(api_at.as_str()), Some(taken.as_str())),
        "down: {j}"
    );
    let table = s.doze(&["status"]);
    assert!(table.contains(&api_at), "down:\n{table}");
}
