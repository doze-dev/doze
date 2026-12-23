//! A block's own `url` (doze.hcl `url` on a `service` or a `container`), from a real daemon to every reader: the
//! daemon's view (what the app's tile, list, grid and Connect rows read), `doze --json status`, `doze url`,
//! `doze env`, the client `doze connect` runs, and `doze status` once the daemon is down. With names off the host is
//! 127.0.0.1; with names on, in a zone of the test's own, it is the instance's `.doze` name. A service stands for
//! both kinds: no container engine runs here, and the rule that fills the address in is one for the two.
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

fn free_tcp() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

struct Stack {
    project: PathBuf,
    home: PathBuf,
    run: RunDir,
    /// Where the stand-in clients are: the only folder on `PATH` besides the system's.
    bin: PathBuf,
}

impl Stack {
    /// `doze <args>`: its stdout and stderr.
    fn doze(&self, args: &[&str]) -> (String, String) {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_doze"))
            .args(args)
            .current_dir(&self.project)
            .env("DOZE_HOME", &self.home)
            .env("NO_COLOR", "1")
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .env_remove("DOZE_ZONE")
            .output()
            .unwrap();
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// `name` as `doze --json status` lists it.
    fn json(&self, name: &str) -> Value {
        let v: Value = serde_json::from_str(&self.doze(&["--json", "status"]).0).unwrap();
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
        let w = doze_os::local::LocalStream::connect(&self.run.socket()).unwrap();
        w.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        let mut r = BufReader::new(w.try_clone().unwrap());
        let mut w = w;
        w.write_all(b"{\"hello\":{\"proto\":2,\"client\":\"test\"}}\n")
            .unwrap();
        let mut s = String::new();
        r.read_line(&mut s).unwrap();
        w.write_all(b"{\"id\":1,\"op\":\"status\"}\n").unwrap();
        s.clear();
        r.read_line(&mut s).unwrap();
        let v: Value = serde_json::from_str(&s).unwrap();
        v["response"]["instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == name)
            .cloned()
            .unwrap()
    }
}

/// A program on the stack's `PATH` that prints its name, its arguments and the password variables it was given.
fn stand_in(bin: &Path, name: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = bin.join(name);
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\necho \"{name} $* PGPASSWORD=$PGPASSWORD REDISCLI_AUTH=$REDISCLI_AUTH\"\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The stack's doze.hcl: a service with a database's url, one with a cache's, one whose url speaks something doze
/// knows no client for, and one that writes none. Each is ready as soon as it has said so, and then waits.
fn hcl(data: &Path, names: bool, ports: [u16; 4]) -> String {
    let [db, cache, queue, plain] = ports;
    let service = |name: &str, port: u16, url: &str| {
        format!(
            "service \"{name}\" {{\n  run   = \"echo up; exec sleep 600\"\n  port  = {port}\n  ready = log(\"up\")\n{url}}}\n\n"
        )
    };
    format!(
        "stack = \"ownurl\"\ndata_dir = \"{}\"\n\ndefaults {{\n  names = {names}\n}}\n\n{}{}{}{}app \"api\" {{\n  run = \"exec sleep 600\"\n  env = {{ DATABASE_URL = service.db.url }}\n}}\n",
        data.display(),
        service(
            "db",
            db,
            "  url   = \"postgres://shop:s3cret@$HOST:$PORT/shop\"\n"
        ),
        service("cache", cache, "  url   = \"redis://$HOST:$PORT/1\"\n"),
        service(
            "queue",
            queue,
            "  url   = \"amqp://guest:guest@$HOST:$PORT\"\n"
        ),
        service("plain", plain, ""),
    )
}

/// Starts the stack's daemon, in a zone of its own when `names`; the stack and the daemon's waiter.
fn start(
    root: &Path,
    names: bool,
    ports: [u16; 4],
) -> (
    Stack,
    std::thread::JoinHandle<std::io::Result<std::process::ExitStatus>>,
) {
    let (project, data, home, bin) = (
        root.join("p"),
        root.join("d"),
        root.join("h"),
        root.join("bin"),
    );
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    for client in ["psql", "redis-cli"] {
        stand_in(&bin, client);
    }
    std::fs::write(project.join("doze.hcl"), hcl(&data, names, ports)).unwrap();
    let dns = UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_doze"))
        .args(["__daemon", "--config"])
        .arg(project.join("doze.hcl"))
        .env("DOZE_HOME", &home)
        .env("DOZE_ZONE_RESOLVER", &dns)
        .env("DOZE_ZONE_INGRESS", format!("127.0.0.1:{}", free_tcp()))
        .env("DOZE_ZONE_INGRESS_TLS", format!("127.0.0.1:{}", free_tcp()))
        .env_remove("DOZE_ZONE")
        .stderr(std::fs::File::create(root.join("daemon.log")).unwrap())
        .spawn()
        .unwrap();
    let reaped = std::thread::spawn(move || child.wait());
    let s = Stack {
        project,
        home,
        run: RunDir::of(&data),
        bin,
    };
    let t = Instant::now();
    while !ctl::running(&s.run) {
        assert!(t.elapsed() < Duration::from_secs(15), "the daemon serves");
        std::thread::sleep(Duration::from_millis(100));
    }
    (s, reaped)
}

/// Every reader says `name`'s url is `url`, from the one view.
fn every_reader_says(s: &Stack, name: &str, url: &str, var: &str) {
    let v = s.view(name);
    assert_eq!(v["url"], url, "the daemon's view {v}");
    assert_eq!(v["env_var"], var, "{v}");
    assert_eq!(v["env"][var], url, "{v}");
    assert_eq!(
        v["open_url"].as_str().unwrap_or(""),
        "",
        "not a web page, so nothing for Open: {v}"
    );
    assert_eq!(s.json(name)["url"], url, "doze --json status");
    assert_eq!(
        s.json(name)["live"]["url"],
        url,
        "the view inside status's JSON"
    );
    assert_eq!(s.doze(&["url", name]).0.trim(), url, "doze url");
    let env = s.doze(&["env", name]).0;
    assert!(
        env.contains(&format!("export {var}='{url}'")),
        "doze env {name}:\n{env}"
    );
}

fn run(names: bool) {
    let root = Temp(std::env::temp_dir().join(format!(
        "dzurl-{}-{}",
        std::process::id(),
        if names { "on" } else { "off" }
    )));
    let ports = [free_tcp(), free_tcp(), free_tcp(), free_tcp()];
    let [db, cache, queue, plain] = ports;
    let (s, reaped) = start(&root.0, names, ports);
    let host = |name: &str| {
        if names {
            format!("{name}.ownurl.doze")
        } else {
            "127.0.0.1".to_owned()
        }
    };
    let db_url = format!("postgres://shop:s3cret@{}:{db}/shop", host("db"));
    let cache_url = format!("redis://{}:{cache}/1", host("cache"));
    let queue_url = format!("amqp://guest:guest@{}:{queue}", host("queue"));
    every_reader_says(&s, "db", &db_url, "DB_URL");
    every_reader_says(&s, "cache", &cache_url, "CACHE_URL");
    every_reader_says(&s, "queue", &queue_url, "QUEUE_URL");

    // The client is chosen by the scheme and signed in as the url says; the password is in its variable, never an
    // argument. It dials the address the view says (`endpoint`), where doze listens for the instance.
    let at = s.view("db")["endpoint"].as_str().unwrap().to_owned();
    let (dial_host, dial_port) = at.rsplit_once(':').unwrap();
    let (out, err) = s.doze(&["connect", "db"]);
    assert_eq!(
        out.trim(),
        format!(
            "psql -h {dial_host} -p {dial_port} -U shop -d shop PGPASSWORD=s3cret REDISCLI_AUTH="
        ),
        "stderr:\n{err}"
    );
    assert!(err.contains("psql on db"), "{err}");
    let (out, err) = s.doze(&["connect", "cache"]);
    assert!(
        out.starts_with("redis-cli -h ") && out.trim().ends_with("-n 1 PGPASSWORD= REDISCLI_AUTH="),
        "{out}\nstderr:\n{err}"
    );
    // A scheme doze knows no client for: it says so, and the address.
    let (out, err) = s.doze(&["connect", "queue"]);
    assert_eq!(out, "");
    assert!(err.contains("doze knows no client for amqp://"), "{err}");
    assert!(err.contains(&format!("queue is at {queue_url}")), "{err}");

    // A service that writes no url reads as it did before the argument: no url of its own, no variable, no client.
    let v = s.view("plain");
    for absent in ["env_var", "env", "client", "connect"] {
        assert!(v.get(absent).is_none(), "{absent} in {v}");
    }
    let open = v["open_url"].as_str().unwrap_or("").to_owned();
    assert!(open.starts_with("http://"), "{v}");
    assert_eq!(v["url"], open.as_str(), "what Open opens, as before: {v}");
    let (_, err) = s.doze(&["connect", "plain"]);
    assert!(err.contains("service plain writes no url"), "{err}");
    assert!(!s.doze(&["env"]).0.contains(&plain.to_string()));

    // The app is handed the same address by its reference, read by the daemon that runs it.
    let env = s.doze(&["env"]).0;
    assert!(env.contains(&format!("export DB_URL='{db_url}'")), "{env}");

    // Down: `doze status` says the url the next up will, by the daemon's own rule.
    assert_eq!(ctl::stop(&s.run), Ok(true));
    let _ = reaped.join();
    for (name, url) in [
        ("db", &db_url),
        ("cache", &cache_url),
        ("queue", &queue_url),
    ] {
        let j = s.json(name);
        assert_eq!(j["url"], url.as_str(), "down: {j}");
        assert!(j.get("live").is_none(), "down: {j}");
    }
    assert_eq!(s.json("plain")["url"].as_str().unwrap_or(""), "");
}

#[test]
fn with_names_off_every_reader_says_the_url_at_loopback() {
    if !Path::new("/bin/sh").exists() || cfg!(windows) {
        return;
    }
    run(false);
}

#[test]
fn with_names_on_every_reader_says_the_url_at_the_doze_name() {
    if !Path::new("/bin/sh").exists() || cfg!(windows) {
        return;
    }
    run(true);
}
