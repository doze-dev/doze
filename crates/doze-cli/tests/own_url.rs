//! A block's own `url` (doze.hcl `url` on a `service` or a `container`), from a real daemon to every reader: the
//! daemon's view (what the app's tile, list, grid and Connect rows read), `doze --json status`, `doze url`,
//! `doze env`, the client `doze connect` runs, and `doze status` once the daemon is down. With names off the host is
//! 127.0.0.1; with names on, in a zone of the test's own, it is the instance's `.doze` name. A service stands for
//! both kinds: no container engine runs here, and the rule that fills the address in is one for the two. Then an edit to
//! `url` alone: `doze up` has every reader say the new one, and nothing restarts.
#![cfg(unix)] // the services and the stand-in clients are shell lines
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

/// A folder for one test, by the path the system resolves it to (a Mac's `/var` is `/private/var`): the daemon is told
/// the path of doze.hcl and each `doze` finds it from its folder, and the two must name one stack.
fn temp(test: &str) -> Temp {
    let dir = std::env::temp_dir().join(format!("dzurl-{}-{test}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    Temp(dir.canonicalize().unwrap())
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

impl Drop for Stack {
    /// Stops the daemon whatever the test did.
    fn drop(&mut self) {
        let _ = ctl::stop(&self.run);
    }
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
            .env("DOZE_ZONE", "on")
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
        let mut r = self.asked("{\"id\":1,\"op\":\"status\"}\n");
        let v = next(&mut r);
        v["response"]["instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == name)
            .cloned()
            .unwrap()
    }

    /// A connection to the daemon that has sent `request`: what it answers.
    fn asked(&self, request: &str) -> BufReader<doze_os::local::LocalStream> {
        let w = doze_os::local::LocalStream::connect(&self.run.socket()).unwrap();
        w.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        let mut r = BufReader::new(w.try_clone().unwrap());
        let mut w = w;
        w.write_all(b"{\"hello\":{\"proto\":2,\"client\":\"test\"}}\n")
            .unwrap();
        let mut s = String::new();
        r.read_line(&mut s).unwrap();
        w.write_all(request.as_bytes()).unwrap();
        r
    }
}

fn next(r: &mut BufReader<doze_os::local::LocalStream>) -> Value {
    let mut s = String::new();
    r.read_line(&mut s).unwrap();
    serde_json::from_str(&s).unwrap()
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
/// knows no client for, and one that writes none. Each is ready as soon as it has said so, and then waits. The app
/// writes the address it was given to `given`, in its folder.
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
    .replace(
        "run = \"exec sleep 600\"",
        "run = \"echo $DATABASE_URL > given.tmp; mv given.tmp given; exec sleep 600\"",
    )
}

/// The stack `hcl` (its data in `d` of `root`) laid out, nothing running.
fn laid(root: &Path, hcl: &str) -> Stack {
    let (project, bin) = (root.join("p"), root.join("bin"));
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    for client in ["psql", "redis-cli"] {
        stand_in(&bin, client);
    }
    std::fs::write(project.join("doze.hcl"), hcl).unwrap();
    Stack {
        project,
        home: root.join("h"),
        run: RunDir::of(&root.join("d")),
        bin,
    }
}

/// [`laid`], and its daemon started, any names in a zone of its own; the stack and the daemon's waiter.
fn start(
    root: &Path,
    hcl: &str,
) -> (
    Stack,
    std::thread::JoinHandle<std::io::Result<std::process::ExitStatus>>,
) {
    let s = laid(root, hcl);
    let dns = UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_doze"))
        .args(["__daemon", "--config"])
        .arg(s.project.join("doze.hcl"))
        .env("DOZE_HOME", &s.home)
        .env("DOZE_ZONE_RESOLVER", &dns)
        .env("DOZE_ZONE_INGRESS", format!("127.0.0.1:{}", free_tcp()))
        .env("DOZE_ZONE_INGRESS_TLS", format!("127.0.0.1:{}", free_tcp()))
        .env("DOZE_ZONE", "on")
        .stderr(std::fs::File::create(root.join("daemon.log")).unwrap())
        .spawn()
        .unwrap();
    let reaped = std::thread::spawn(move || child.wait());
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

/// A service that writes no url (`plain`, on `port`) reads as it did before the argument: no url of its own, no
/// variable, no client.
fn reads_as_before(s: &Stack, port: u16) {
    let v = s.view("plain");
    for absent in ["env_var", "env", "client", "connect"] {
        assert!(v.get(absent).is_none(), "{absent} in {v}");
    }
    let open = v["open_url"].as_str().unwrap_or("").to_owned();
    assert!(open.starts_with("http://"), "{v}");
    assert_eq!(v["url"], open.as_str(), "what Open opens, as before: {v}");
    let (_, err) = s.doze(&["connect", "plain"]);
    assert!(err.contains("service plain writes no url"), "{err}");
    assert!(!s.doze(&["env"]).0.contains(&port.to_string()));
}

fn run(names: bool) {
    let root = temp(&format!("read-{}", if names { "on" } else { "off" }));
    let ports = [free_tcp(), free_tcp(), free_tcp(), free_tcp()];
    let [db, cache, queue, plain] = ports;
    let (s, reaped) = start(&root.0, &hcl(&root.0.join("d"), names, ports));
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

    reads_as_before(&s, plain);

    let env = s.doze(&["env"]).0;
    assert!(env.contains(&format!("export DB_URL='{db_url}'")), "{env}");
    // The app is handed the same address by its reference: what its own process has in its variable.
    let (out, err) = s.doze(&["up", "api"]);
    let (given, t) = (s.project.join("given"), Instant::now());
    while !given.exists() {
        assert!(t.elapsed() < Duration::from_secs(15), "{out}\n{err}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(std::fs::read_to_string(given).unwrap().trim(), db_url);

    let log = std::fs::read_to_string(root.0.join("daemon.log")).unwrap();
    assert!(
        !log.contains("s3cret"),
        "the daemon's log says no url: {log}"
    );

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
    run(false);
}

#[test]
fn with_names_on_every_reader_says_the_url_at_the_doze_name() {
    run(true);
}

/// A stack whose `db` and `plain` say these url lines, with an output that reads `db`'s; and an app that does, when
/// `app`.
fn edited(data: &Path, names: bool, [db, plain]: [u16; 2], urls: [&str; 2], app: bool) -> String {
    let service = |name: &str, port: u16, url: &str| {
        format!(
            "service \"{name}\" {{\n  run   = \"echo up; exec sleep 600\"\n  port  = {port}\n  ready = log(\"up\")\n{url}}}\n\n"
        )
    };
    let reads =
        "app \"api\" {\n  run = \"exec sleep 600\"\n  env = { DATABASE_URL = service.db.url }\n}\n";
    format!(
        "stack = \"ownurl\"\ndata_dir = \"{}\"\n\ndefaults {{\n  names = {names}\n}}\n\n{}{}output \"db\" {{\n  value = service.db.url\n}}\n{}",
        data.display(),
        service("db", db, urls[0]),
        service("plain", plain, urls[1]),
        if app { reads } else { "" },
    )
}

/// What runs: the daemon's pid and each service's.
fn running(s: &Stack) -> (Option<u32>, Value, Value) {
    let pid = |name: &str| {
        let pid = s.view(name)["pid"].clone();
        assert!(pid.as_i64().unwrap_or(0) > 0, "{name} is awake");
        pid
    };
    (ctl::pid(&s.run), pid("db"), pid("plain"))
}

const ONE: &str = "  url = \"postgres://shop:one@$HOST:$PORT/shop\"\n";
const TWO: &str = "  url = \"postgres://shop:two@$HOST:$PORT/shop\"\n";
const AMQP: &str = "  url = \"amqp://$HOST:$PORT\"\n";

/// `doze up <args>`: its stderr, once `db` and `plain` are awake.
fn up(s: &Stack, args: &[&str]) -> String {
    let mut all = vec!["up", "db", "plain"];
    all.extend_from_slice(args);
    let (out, err) = s.doze(&all);
    assert!(out.contains("db awake"), "{out}\n{err}");
    err
}

fn edit_the_url(names: bool) {
    let root = temp(&format!("edit-{}", if names { "on" } else { "off" }));
    let ports = [free_tcp(), free_tcp()];
    let host = |name: &str| {
        if names {
            format!("{name}.ownurl.doze")
        } else {
            "127.0.0.1".to_owned()
        }
    };
    let data = root.0.join("d");
    let hcl = |urls: [&str; 2], app: bool| edited(&data, names, ports, urls, app);
    let db_url = |pw: &str| format!("postgres://shop:{pw}@{}:{}/shop", host("db"), ports[0]);
    let (s, _reaped) = start(&root.0, &hcl([ONE, ""], false));
    let write = |text: String| std::fs::write(s.project.join("doze.hcl"), text).unwrap();
    up(&s, &[]);
    let (before, plain_before) = (running(&s), s.view("plain"));

    // One url changed, one written where there was none (its port was fronted as http till now). A dry run says so.
    write(hcl([TWO, AMQP], false));
    let (out, _) = s.doze(&["up", "db", "--dry-run"]);
    assert!(out.contains("read the urls of db, plain again"), "{out}");
    assert!(!out.contains("restart the daemon"), "{out}");
    assert_eq!(
        s.view("db")["url"],
        db_url("one"),
        "a dry run changes nothing"
    );

    // An open page follows the instances: it is told the new url, and that the file was read again.
    let mut page = s.asked("{\"id\":1,\"op\":\"subscribe\",\"topics\":[\"instances\"]}\n");
    let err = up(&s, &[]);
    let told = std::iter::repeat_with(|| next(&mut page))
        .take(50)
        .find(|f| f.get("reread").is_some())
        .expect("a frame says the file was read again");
    assert!(
        told["instances"].to_string().contains(&db_url("two")),
        "{told}"
    );
    assert!(
        err.contains("read the urls of db, plain again from doze.hcl"),
        "{err}"
    );
    assert!(!err.contains("restarted the"), "{err}");
    assert_eq!(running(&s), before, "nothing restarted");
    every_reader_says(&s, "db", &db_url("two"), "DB_URL");
    let amqp_url = format!("amqp://{}:{}", host("plain"), ports[1]);
    every_reader_says(&s, "plain", &amqp_url, "PLAIN_URL");
    let outputs = s.doze(&["output", "db"]).0;
    assert!(outputs.contains(&db_url("two")), "{outputs}");
    let at = s.view("plain")["endpoint"].as_str().unwrap().to_owned();
    std::net::TcpStream::connect(&at).expect("its port still takes connections");

    // Converged: another up reads nothing. The url taken out again: as the block was before it had one.
    let err = up(&s, &[]);
    assert!(!err.contains("again from doze.hcl"), "{err}");
    write(hcl([TWO, ""], false));
    let err = up(&s, &[]);
    assert!(err.contains("read plain's url again"), "{err}");
    let plain = s.view("plain");
    for field in ["url", "open_url", "env_var", "client", "address"] {
        assert_eq!(
            plain.get(field),
            plain_before.get(field),
            "{field}: {plain}"
        );
    }
    assert_eq!(running(&s), before, "nothing restarted");
}

/// An app that reads the url has to start again to be given it: that edit is a restart. With names off: the daemon
/// `up` starts would take the machine's own front door.
#[test]
fn an_edit_to_a_url_an_app_reads_restarts() {
    let root = temp("app");
    let (ports, data) = ([free_tcp(), free_tcp()], root.0.join("d"));
    let hcl = |url: &str| edited(&data, false, ports, [url, ""], true);
    let s = laid(&root.0, &hcl(ONE));
    up(&s, &["api"]);
    let before = running(&s);
    std::fs::write(s.project.join("doze.hcl"), hcl(TWO)).unwrap();
    let err = up(&s, &["api"]);
    assert!(
        err.contains("restarted the doze daemon: api changed in doze.hcl"),
        "{err}"
    );
    assert_ne!(running(&s).0, before.0);
    let url = format!("postgres://shop:two@127.0.0.1:{}/shop", ports[0]);
    assert_eq!(s.view("db")["url"], url);
}

/// A url changed together with something else that runs, in the block or in the stack's settings: a restart, which
/// takes both, and never a reread that leaves the rest behind unsaid.
#[test]
fn an_edit_to_a_url_and_more_restarts() {
    let root = temp("more");
    let (ports, data) = ([free_tcp(), free_tcp()], root.0.join("d"));
    let hcl = |url: &str| edited(&data, false, ports, [url, ""], false);
    let s = laid(&root.0, &hcl(ONE));
    up(&s, &[]);
    let two = |pw: &str| format!("postgres://shop:{pw}@127.0.0.1:{}/shop", ports[0]);
    for (text, pw, why) in [
        (
            hcl(&format!("  protocol = \"udp\"\n{TWO}")),
            "two",
            "db changed in doze.hcl",
        ),
        (
            hcl(&format!("  protocol = \"udp\"\n{ONE}"))
                .replace("defaults {", "defaults {\n  log_runs = 3"),
            "one",
            "defaults changed in doze.hcl",
        ),
    ] {
        let before = running(&s);
        std::fs::write(s.project.join("doze.hcl"), text).unwrap();
        let refused = next(&mut s.asked("{\"id\":1,\"op\":\"reread\"}\n"));
        assert!(refused.to_string().contains("takes a restart"), "{refused}");
        let err = up(&s, &[]);
        assert!(
            err.contains(&format!("restarted the doze daemon: {why}")),
            "{err}"
        );
        assert_ne!(running(&s).0, before.0);
        assert_eq!(s.view("db")["url"], two(pw));
        // Converged: the next one has nothing to say.
        assert!(!up(&s, &[]).contains("restarted"));
    }
}

/// An instance removed while the stack runs stays removed when the file is read again: its name is free, and nothing
/// says it is there.
#[test]
fn a_reread_does_not_bring_back_what_was_removed() {
    let root = temp("removed");
    let (ports, data) = ([free_tcp(), free_tcp()], root.0.join("d"));
    let hcl = |urls: [&str; 2]| edited(&data, false, ports, urls, false);
    let s = laid(&root.0, &hcl([ONE, ""]));
    up(&s, &[]);
    let ask = |r: &str| next(&mut s.asked(&format!("{{\"id\":1,{r}}}\n"))).to_string();
    let removed = ask("\"op\":\"remove\",\"db\":\"plain\"");
    assert!(removed.contains("\"ok\":true"), "{removed}");
    std::fs::write(s.project.join("doze.hcl"), hcl([TWO, AMQP])).unwrap();
    let read = ask("\"op\":\"reread\"");
    assert!(read.contains("\"ok\":true"), "{read}");
    let url = format!("postgres://shop:two@127.0.0.1:{}/shop", ports[0]);
    assert_eq!(s.view("db")["url"], url, "the one that is there is read");
    let block = format!(
        "\"op\":\"add\",\"block\":\"service \\\"plain\\\" {{\\n  run = \\\"exec sleep 600\\\"\\n  port = {}\\n}}\\n\"",
        ports[1]
    );
    let added = ask(&block);
    assert!(added.contains("\"ok\":true"), "{added}");
}

#[test]
fn an_edit_to_a_url_alone_is_said_without_a_restart() {
    edit_the_url(false);
}

#[test]
fn an_edit_to_a_url_alone_is_said_without_a_restart_with_names_on() {
    edit_the_url(true);
}

/// Two services that read a `sensitive` variable: in `db`'s url and run line, and in the setup command of `bad`,
/// which fails.
fn with_a_secret(data: &Path, port: u16) -> String {
    format!(
        r#"stack = "ownurl"
data_dir = "{}"

defaults {{
  names = false
}}

variable "pw" {{
  default   = "s3cret"
  sensitive = true
}}

service "db" {{
  run   = "echo ${{var.pw}} > /dev/null; echo up; exec sleep 600"
  port  = {port}
  ready = log("up")
  url   = "postgres://shop:${{var.pw}}@$HOST:$PORT/shop"
}}

service "bad" {{
  run   = "exec sleep 600"
  setup = ["exit 3 # ${{var.pw}}"]
}}
"#,
        data.display()
    )
}

/// Every file under `dir` that holds `text`.
fn files_with(dir: &Path, text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let (path, kind) = (e.path(), e.file_type().unwrap());
        if kind.is_dir() {
            out.extend(files_with(&path, text));
        } else if kind.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            if String::from_utf8_lossy(&bytes).contains(text) {
                out.push(path);
            }
        }
    }
    out
}

/// A secret is shown as doze.hcl writes it, running and stopped, in words and in JSON; asked for by name it is whole.
#[test]
fn a_secret_is_shown_as_it_is_written_and_given_when_asked_for() {
    let root = temp("secret");
    let port = free_tcp();
    let data = root.0.join("d");
    let (s, reaped) = start(&root.0, &with_a_secret(&data, port));
    let real = format!("postgres://shop:s3cret@127.0.0.1:{port}/shop");
    let shown = format!("postgres://shop:${{var.pw}}@127.0.0.1:{port}/shop");

    let (out, err) = s.doze(&["up", "db", "bad"]);
    let said = format!("{out}{err}");
    assert!(said.contains("db awake"), "{said}");
    assert!(
        said.contains("exit 3 # ${var.pw}") && !said.contains("s3cret"),
        "the failed setup names its command: {said}"
    );
    for args in [
        &["status"][..],
        &["status", "--graph"],
        &["--json", "status"],
        &["why", "db"],
        &["why", "bad"],
        &["--json", "why", "bad"],
        &["logs", "bad"],
        &["lint"],
        &["sync", "--dry-run"],
        &["up", "--dry-run"],
        &["connect", "bad"],
    ] {
        let (out, err) = s.doze(args);
        assert!(
            !format!("{out}{err}").contains("s3cret"),
            "{args:?}: {out}{err}"
        );
    }
    let view = s.view("db");
    assert_eq!(view["url"], real.as_str(), "what connects has it: {view}");
    assert_eq!(view["url_shown"], shown.as_str(), "{view}");
    assert!(
        view["run"].as_str().unwrap().contains("echo ${var.pw} >"),
        "{view}"
    );
    assert!(!s.view("bad").to_string().contains("s3cret"));
    let json = s.json("db");
    assert_eq!(json["url"], shown.as_str(), "{json}");
    assert_eq!(json["live"]["env"]["DB_URL"], shown.as_str(), "{json}");
    // Asked for by name.
    assert_eq!(s.doze(&["url", "db"]).0.trim(), real);
    assert!(s.doze(&["env", "db"]).0.contains(&real));
    assert!(s.doze(&["connect", "db"]).0.contains("PGPASSWORD=s3cret"));

    assert_eq!(files_with(&data, "s3cret"), Vec::<PathBuf>::new());
    let log = std::fs::read_to_string(root.0.join("daemon.log")).unwrap();
    assert!(!log.contains("s3cret"), "{log}");

    assert_eq!(ctl::stop(&s.run), Ok(true));
    let _ = reaped.join();
    let json = s.json("db");
    assert_eq!(json["url"], shown.as_str(), "down: {json}");
    assert!(!json.to_string().contains("s3cret"), "down: {json}");
}
