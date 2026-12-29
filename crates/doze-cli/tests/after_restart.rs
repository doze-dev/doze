//! After a restart of the computer the projects that ran come back, asleep: the built `doze` with its real daemon, a
//! person's home that is a temporary folder, and a computer that restarts because the test says so.
#![cfg(unix)] // WHY: the login item and the boot id are not made for Windows yet
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "support/program.rs"]
mod program;

use doze_projects::{Project, StackKey, settings};
use std::cell::RefCell;
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A person's computer.
struct Computer {
    root: PathBuf,
    boot: RefCell<String>,
    /// More of the environment of each `doze`.
    env: RefCell<Vec<(&'static str, &'static str)>>,
}

struct Ran {
    ok: bool,
    said: String,
}

impl Computer {
    fn new(tag: &str) -> Computer {
        // Short: a control socket's path has about 100 bytes.
        let root = PathBuf::from(format!("/tmp/dzr-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let shared = root.join(".doze/shared");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(shared.join("names-off"), "").unwrap();
        Computer {
            root: root.canonicalize().unwrap(),
            boot: RefCell::new("boot-1".into()),
            env: RefCell::default(),
        }
    }

    fn home(&self) -> PathBuf {
        self.root.join(".doze")
    }

    fn doze_in(&self, dir: &Path, args: &[&str]) -> Ran {
        let mut cmd = program::doze(&self.home());
        let out = cmd
            .env("HOME", &self.root)
            .env("DOZE_TEST_LOGIN", &self.root)
            .env("DOZE_TEST_BOOT", self.boot.borrow().as_str())
            .env("DOZE_ZONE", "off")
            .env("DOCKER_HOST", "unix:///nowhere")
            .env_remove("CI")
            .envs(self.env.borrow().iter().copied())
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        Ran {
            ok: out.status.success(),
            said: String::from_utf8_lossy(&said).into_owned(),
        }
    }

    /// What the login item runs.
    fn login(&self) {
        let ran = self.doze_in(&self.root, &["__after-restart"]);
        assert!(ran.ok, "{}", ran.said);
    }

    fn restarts(&self) {
        self.boot.borrow_mut().push('+');
        self.login();
    }

    /// A project that runs `web`, which a connection wakes, and `worker`, which none does.
    fn project(&self, name: &str) -> On<'_> {
        let dir = self.root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let port = free();
        let p = On {
            on: self,
            dir,
            port,
        };
        p.write("");
        p
    }

    /// The login items that are there.
    fn items(&self) -> Vec<doze_os::after_restart::Item> {
        doze_os::after_restart::there(&self.root, None)
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        for p in doze_projects::list(&self.home()) {
            kill(&p);
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A port that nobody has.
fn free() -> u16 {
    let any = TcpListener::bind("127.0.0.1:0").unwrap();
    any.local_addr().unwrap().port()
}

/// Ends the daemon of `p` as a power loss does.
fn kill(p: &Project) {
    let pid = doze_daemon::state_folder::identify(p.dir());
    if let Some(pid) = pid {
        let _ = doze_os::process::kill(pid);
        until("the daemon is gone", || !doze_os::process::alive(pid));
    }
}

fn until(what: &str, is: impl Fn() -> bool) {
    let from = Instant::now();
    while !is() {
        assert!(from.elapsed() < Duration::from_secs(20), "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A project on the computer.
struct On<'a> {
    on: &'a Computer,
    dir: PathBuf,
    port: u16,
}

impl On<'_> {
    fn write(&self, more: &str) {
        let hcl = format!(
            "app \"web\" {{\n  run  = \"echo up | tee web.ran && exec sleep 600\"\n  port = {}\n  ready = log(\"up\")\n}}\n\n\
             app \"worker\" {{\n  run = \"echo up > worker.ran && exec sleep 600\"\n}}\n\n\
             task \"seed\" {{\n  run = \"echo up > seed.ran\"\n}}\n{more}",
            self.port
        );
        std::fs::write(self.dir.join("doze.hcl"), hcl).unwrap();
    }

    fn doze(&self, args: &[&str]) -> Ran {
        self.on.doze_in(&self.dir, args)
    }

    fn up(&self) -> Ran {
        let ran = self.doze(&["up"]);
        assert!(ran.ok, "{}", ran.said);
        until("web ran", || self.ran("web"));
        ran
    }

    fn ran(&self, block: &str) -> bool {
        self.dir.join(format!("{block}.ran")).exists()
    }

    fn forget_what_ran(&self) {
        for block in ["web", "worker", "seed"] {
            let _ = std::fs::remove_file(self.dir.join(format!("{block}.ran")));
        }
    }

    fn record(&self) -> Project {
        let config = self.dir.canonicalize().unwrap().join("doze.hcl");
        let key = StackKey::for_config(&self.on.home(), &config);
        doze_projects::load(key.dir()).unwrap().expect("no record")
    }

    fn runs(&self) -> bool {
        doze_daemon::state_folder::identify(self.record().dir()).is_some()
    }

    fn power_loss(&self) {
        kill(&self.record());
        self.forget_what_ran();
    }

    fn is_back_asleep(&self) {
        assert!(self.runs(), "it is not back");
        // Long enough for anything that starts by itself to have started.
        std::thread::sleep(Duration::from_millis(400));
        for block in ["web", "worker", "seed"] {
            assert!(!self.ran(block), "{block} ran");
        }
        drop(TcpStream::connect(("127.0.0.1", self.port)).expect("nothing answers"));
        until("a connection wakes web", || self.ran("web"));
        assert!(!self.ran("worker") && !self.ran("seed"));
    }
}

#[test]
fn a_power_loss_brings_it_back_asleep_and_the_next_one_too() {
    let c = Computer::new("power");
    let p = c.project("shop");
    p.up();
    for _ in 0..2 {
        p.power_loss();
        c.restarts();
        p.is_back_asleep();
    }
    let status = p.doze(&["status"]);
    assert!(status.said.contains("doze wake worker"), "{}", status.said);
}

#[test]
fn a_crash_while_the_computer_stays_on_brings_nothing_back() {
    let c = Computer::new("crash");
    let p = c.project("shop");
    p.up();
    p.power_loss();
    c.login();
    assert!(!p.runs());
}

#[test]
fn what_a_person_ended_stays_down_and_what_the_shutdown_ended_comes_back() {
    let c = Computer::new("down");
    let (person, app) = (c.project("person"), c.project("app"));
    person.up();
    app.up();
    assert!(person.doze(&["down"]).ok);
    assert!(app.doze(&["--json", "-y", "down", "--for-shutdown"]).ok);
    // The app goes over all of them: one that is down stays as the person left it.
    assert!(person.doze(&["--json", "-y", "down", "--for-shutdown"]).ok);
    app.forget_what_ran();
    c.restarts();
    assert!(!person.runs());
    app.is_back_asleep();
}

/// It was down for good by a file that does not load any more.
#[test]
fn a_down_counts_when_doze_hcl_does_not_load() {
    let c = Computer::new("broken");
    let p = c.project("shop");
    p.up();
    p.write("nonsense {");
    let down = p.doze(&["down"]);
    assert!(down.ok, "{}", down.said);
    p.write("");
    c.restarts();
    assert!(!p.runs());
}

#[test]
fn what_was_edited_is_left_down_and_said() {
    let c = Computer::new("edited");
    let p = c.project("shop");
    p.up();
    p.power_loss();
    p.write("\n# a comment is no other project\n");
    c.restarts();
    p.is_back_asleep();

    p.power_loss();
    p.write("\napp \"new\" {\n  run = \"echo up > web.ran && exec sleep 600\"\n}\n");
    c.restarts();
    assert!(!p.runs() && !p.ran("web"));
    let why = "did not come back after the restart: doze.hcl was edited since it ran";
    for command in [&["status"][..], &["doctor", "--look"]] {
        let said = p.doze(command).said;
        assert!(said.contains(why), "{command:?}: {said}");
    }
    p.up();
    assert_eq!(p.record().not_back(), None);
}

#[test]
fn what_is_gone_or_does_not_load_is_left_and_the_others_come_back() {
    let c = Computer::new("gone");
    let (gone, broken, fine) = (c.project("gone"), c.project("broken"), c.project("fine"));
    for p in [&gone, &broken, &fine] {
        p.up();
        p.power_loss();
    }
    let (gone_was, away) = (gone.record(), c.root.join("away"));
    std::fs::rename(&gone.dir, &away).unwrap();
    broken.write("nonsense {");
    c.restarts();
    fine.is_back_asleep();
    let why = |p: &Project| {
        let now = doze_projects::load(p.dir()).unwrap().unwrap();
        now.not_back().unwrap_or("nothing said").to_owned()
    };
    assert!(why(&gone_was).contains("is gone"), "{}", why(&gone_was));
    let broken = why(&broken.record());
    assert!(broken.starts_with("doze.hcl does not load"), "{broken}");
    // The folder is there at the next login.
    std::fs::rename(&away, &gone.dir).unwrap();
    c.login();
    gone.is_back_asleep();
}

#[test]
fn a_port_that_is_taken_fails_its_block_and_no_more() {
    let c = Computer::new("taken");
    let p = c.project("shop");
    let free = free();
    let api = format!(
        "\napp \"api\" {{\n  run = \"echo up; exec sleep 600\"\n  port = {free}\n  ready = log(\"up\")\n}}\n"
    );
    p.write(&api);
    p.up();
    p.power_loss();
    let _taker = TcpListener::bind(("127.0.0.1", free)).unwrap();
    c.restarts();
    let status = p.doze(&["status"]).said;
    p.is_back_asleep();
    assert!(status.contains("failed"), "{status}");
}

#[test]
fn the_item_is_put_there_once_and_said_once() {
    let c = Computer::new("item");
    let p = c.project("shop");
    let said = p.up().said;
    assert!(said.contains("doze settings after-restart off"), "{said}");
    let [item] = c.items().try_into().unwrap();
    assert_eq!(item.program(), Some(PathBuf::from(program::BUILT)));
    assert!(!p.doze(&["up"]).said.contains("after-restart"));
    // The program it runs is gone: another one takes its place, without a word.
    item.put(&c.root.join("moved/doze")).unwrap();
    assert!(!p.doze(&["up"]).said.contains("after-restart"));
    assert_eq!(item.program(), Some(PathBuf::from(program::BUILT)));
    // One that is there stays, whoever put it there.
    item.put(Path::new("/bin/sh")).unwrap();
    p.doze(&["up"]);
    assert_eq!(item.program(), Some(PathBuf::from("/bin/sh")));
}

#[test]
fn off_brings_nothing_back_and_on_again_only_what_runs_from_then_on() {
    let c = Computer::new("off");
    let (p, q) = (c.project("shop"), c.project("blog"));
    p.up();
    q.up();
    assert!(p.doze(&["settings", "after-restart", "off"]).ok);
    assert!(c.items().is_empty() && !settings::after_restart(&c.home()));
    // Nor does an `up` put it back.
    q.doze(&["up"]);
    assert!(c.items().is_empty());
    p.power_loss();
    c.restarts();
    assert!(!p.runs());
    assert!(p.doze(&["settings", "after-restart", "on"]).ok);
    assert_eq!(c.items().len(), 1);
    q.power_loss();
    c.restarts();
    assert!(!p.runs());
    q.is_back_asleep();
}

#[test]
fn no_item_in_ci_nor_for_another_doze_home() {
    let c = Computer::new("ci");
    c.env.replace(vec![("CI", "true")]);
    let p = c.project("shop");
    assert!(!p.up().said.contains("after-restart"));
    assert!(c.items().is_empty());
    let settings = p.doze(&["settings"]).said;
    assert!(
        settings.contains("it does not work here: not in CI"),
        "{settings}"
    );
    // Another home, which is not the person's own.
    c.env
        .replace(vec![("DOZE_TEST_LOGIN", "/tmp/nobody-at-all")]);
    assert!(!p.doze(&["up"]).said.contains("after-restart"));
    let settings = p.doze(&["settings"]).said;
    assert!(settings.contains("not your own ~/.doze"), "{settings}");
}

/// Whoever has the project's lock brings it up, or ends it.
#[test]
fn a_project_somebody_is_at_is_left_to_them() {
    let c = Computer::new("lock");
    let p = c.project("shop");
    p.up();
    p.power_loss();
    let run = doze_daemon::ctl::RunDir::of(p.record().dir());
    let lock = doze_daemon::ctl::StackLock::try_take(&run).unwrap();
    assert!(lock.is_some());
    c.restarts();
    assert!(!p.runs());
    drop(lock);
    c.login();
    p.is_back_asleep();
}

/// A `doze up` that was not carried out is no project that ran.
#[test]
fn an_up_that_never_ran_brings_nothing_back() {
    let c = Computer::new("never");
    let p = c.project("shop");
    let up = p.doze(&["up", "nosuch"]);
    assert!(!up.ok);
    c.restarts();
    assert_eq!(doze_projects::list(&c.home()).len(), 0);
}

/// Containers of its own and one that projects share: their addresses answer, and nobody asks the containers engine for
/// anything, which would start it.
#[test]
fn containers_come_back_without_their_engine() {
    let c = Computer::new("engine");
    let run = c.root.join("engine");
    std::fs::create_dir_all(&run).unwrap();
    let run: &'static str = run.to_string_lossy().into_owned().leak();
    c.env.replace(vec![("DOZE_CONTAINERS_RUN", run)]);
    let p = c.project("shop");
    let ports = [free(), free()];
    p.write(&format!(
        "\ncontainer \"db\" {{\n  image = \"echo:1\"\n  port = {}\n}}\n\
         \ncontainer \"cache\" {{\n  image = \"echo:1\"\n  port = {}\n  shared = true\n}}\n",
        ports[0], ports[1]
    ));
    // No engine is there, so its containers do not start. The project runs all the same.
    p.doze(&["up"]);
    assert!(p.runs());
    p.power_loss();
    let shared = doze_projects::shared::key(&c.home());
    let its = || doze_daemon::state_folder::identify(shared.dir());
    if let Some(pid) = its() {
        doze_os::process::kill(pid).unwrap();
        until("the shared daemon is gone", || {
            !doze_os::process::alive(pid)
        });
    }
    // Whoever asks an engine from here on is seen.
    let place = Path::new(run);
    let engine = UnixListener::bind(doze_containers_client::socket(place)).unwrap();
    let docker = UnixListener::bind(place.join("docker.sock")).unwrap();
    engine.set_nonblocking(true).unwrap();
    docker.set_nonblocking(true).unwrap();
    c.restarts();
    p.is_back_asleep();
    let status = p.doze(&["status"]).said;
    let asleep = |name: &str| {
        let mut lines = status.lines();
        lines.any(|l| l.contains(name) && l.contains("asleep"))
    };
    assert!(asleep("db") && asleep("cache"), "{status}");
    if let Some(pid) = its() {
        doze_os::process::kill(pid).unwrap();
    }
    assert!(engine.accept().is_err() && docker.accept().is_err());
}
