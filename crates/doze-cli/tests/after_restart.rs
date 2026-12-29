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
use std::sync::atomic::{AtomicU32, Ordering};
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

/// A doze that runs.
struct Going {
    child: std::process::Child,
    said: PathBuf,
}

impl Going {
    fn said(&self) -> String {
        String::from_utf8_lossy(&std::fs::read(&self.said).unwrap()).into_owned()
    }

    fn end(mut self) -> Ran {
        let ok = self.child.wait().unwrap().success();
        let said = self.said();
        std::fs::remove_file(&self.said).unwrap();
        Ran { ok, said }
    }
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
        self.start(dir, args, &[]).end()
    }

    /// What it says goes to a file: another test's daemon that starts at the same moment may inherit a pipe, and would keep
    /// it open.
    fn start(&self, dir: &Path, args: &[&str], more: &[(&str, &str)]) -> Going {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("said-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let said = self.root.join(name);
        let out = std::fs::File::create(&said).unwrap();
        let mut cmd = program::doze(&self.home());
        let child = cmd
            .stdin(std::process::Stdio::null())
            .stdout(out.try_clone().unwrap())
            .stderr(out)
            .env("HOME", &self.root)
            .env("DOZE_TEST_LOGIN", &self.root)
            .env("DOZE_TEST_BOOT", self.boot.borrow().as_str())
            .env("DOZE_ZONE", "off")
            .env("DOCKER_HOST", "unix:///nowhere")
            .env_remove("CI")
            .env_remove("DOZE_REAL_MACHINE")
            .envs(self.env.borrow().iter().copied())
            .envs(more.iter().copied())
            .current_dir(dir)
            .args(args)
            .spawn()
            .unwrap();
        Going { child, said }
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
        // The one of the shared containers last: a project's starts it.
        let shared = doze_projects::shared::key(&self.home());
        let all = doze_projects::list(&self.home());
        for dir in all.iter().map(Project::dir).chain([shared.dir()]) {
            kill(dir);
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A port that nobody has.
fn free() -> u16 {
    let any = TcpListener::bind("127.0.0.1:0").unwrap();
    any.local_addr().unwrap().port()
}

/// Ends the daemon of the state folder `dir` as a power loss does.
fn kill(dir: &Path) {
    let pid = doze_daemon::state_folder::identify(dir);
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
        kill(self.record().dir());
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
        // It ran before too, and nothing else would wake it.
        until("worker wakes with it", || self.ran("worker"));
        assert!(!self.ran("seed"));
    }

    fn pid(&self) -> Option<u32> {
        doze_daemon::state_folder::identify(self.record().dir())
    }

    /// What the status shows of `block`.
    fn is(&self, block: &str, state: &str) -> bool {
        let status = self.doze(&["status"]).said;
        status
            .lines()
            .any(|l| l.contains(block) && l.contains(state))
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
}

/// A queue would fill for a worker that nobody sees asleep. To look at the project is no use of it.
#[test]
fn a_worker_wakes_with_the_first_use_and_not_with_a_look() {
    let c = Computer::new("worker");
    let p = c.project("shop");
    p.write("\napp \"jobs\" {\n  run = \"echo up > seed.ran && exec sleep 600\"\n  sleep = \"never\"\n}\n");
    p.up();
    until("jobs ran", || p.ran("seed"));
    p.power_loss();
    c.restarts();
    let status = p.doze(&["status"]).said;
    let waits = "jobs, worker wake with the first use of the project";
    assert!(status.contains(waits), "{status}");
    assert!(!status.contains("doze wake worker"), "{status}");
    p.doze(&["--json", "status"]);
    p.doze(&["logs", "web"]);
    std::thread::sleep(Duration::from_millis(400));
    assert!(!p.ran("web") && !p.ran("worker"));
    assert!(p.doze(&["wake", "web"]).ok);
    until("both ran", || p.ran("worker") && p.ran("seed"));
    until("it is said no more", || {
        !p.doze(&["status"]).said.contains(waits)
    });
}

#[test]
fn what_was_off_or_pinned_is_so_again() {
    let c = Computer::new("kept");
    let p = c.project("shop");
    p.write("\napp \"jobs\" {\n  run = \"echo up > jobs.ran && exec sleep 600\"\n}\n");
    p.up();
    assert!(p.doze(&["off", "jobs"]).ok && p.doze(&["pin", "web"]).ok);
    p.power_loss();
    let _ = std::fs::remove_file(p.dir.join("jobs.ran"));
    c.restarts();
    assert!(p.is("jobs", "off"));
    p.is_back_asleep();
    assert!(p.doze(&["status"]).said.contains("pinned"));
    assert!(p.is("jobs", "off") && !p.ran("jobs"));

    // Nor does the up that brings a terminal's environment change that.
    p.power_loss();
    c.restarts();
    let back = p.pid();
    let said = p.doze(&["up", "web"]).said;
    assert!(
        p.pid() != back && !said.contains("not carried over"),
        "{said}"
    );
    assert!(p.is("jobs", "off") && !p.ran("jobs"));
    assert!(p.doze(&["status"]).said.contains("pinned"));

    // A person's own start begins anew, as ever.
    assert!(p.doze(&["down"]).ok);
    p.up();
    assert!(!p.is("jobs", "off"));
}

const CANARY: &str = "canary-5b1f";

/// Every file under `dir` that has [`CANARY`] in it.
fn with_canary(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for at in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
        if at.is_dir() {
            out.extend(with_canary(&at));
        } else if at.is_file() {
            let all = std::fs::read(&at).unwrap_or_default();
            let has = all.windows(CANARY.len()).any(|w| w == CANARY.as_bytes());
            out.extend(has.then_some(at));
        }
    }
    out
}

/// The person's shell sets `line`, whichever shell it is.
fn shell(c: &Computer, line: &str) {
    for file in [".zshrc", ".profile"] {
        std::fs::write(c.root.join(file), format!("{line}\n")).unwrap();
    }
}

/// A project whose app writes down what it was given.
fn with_key<'a>(c: &'a Computer) -> On<'a> {
    let p = c.project("shop");
    let hcl = format!(
        "app \"web\" {{\n  run  = \"echo \\\"$MYKEY.$TERMKEY\\\" > key; echo up | tee web.ran && exec sleep 600\"\n  port = {}\n  ready = log(\"up\")\n}}\n",
        p.port
    );
    std::fs::write(p.dir.join("doze.hcl"), hcl).unwrap();
    p
}

/// What this doze was started with says how it works; the shell adds to it.
#[test]
fn a_variable_of_doze_in_the_shell_counts_only_when_there_was_none() {
    let c = Computer::new("ours");
    shell(&c, "export DOZE_SAID=shell DOZE_ALONE=shell");
    let p = with_key(&c);
    let hcl = std::fs::read_to_string(p.dir.join("doze.hcl")).unwrap();
    let hcl = hcl.replace("$MYKEY.$TERMKEY", "$DOZE_SAID.$DOZE_ALONE");
    std::fs::write(p.dir.join("doze.hcl"), hcl).unwrap();
    p.up();
    p.power_loss();
    c.env.replace(vec![("DOZE_SAID", "caller")]);
    c.restarts();
    drop(TcpStream::connect(("127.0.0.1", p.port)).unwrap());
    until("web ran", || p.ran("web"));
    let key = std::fs::read_to_string(p.dir.join("key")).unwrap();
    assert_eq!(key.trim(), "caller.shell");
}

#[test]
fn an_app_gets_what_the_persons_shell_sets_and_it_is_written_nowhere() {
    let c = Computer::new("shell");
    shell(&c, &format!("export MYKEY={CANARY}"));
    let p = with_key(&c);
    p.up();
    p.power_loss();
    // As on Ubuntu, where everything has this from the start.
    c.env
        .replace(vec![("PATH", "/usr/bin:/bin:/usr/games:/snap/bin")]);
    c.restarts();
    drop(TcpStream::connect(("127.0.0.1", p.port)).unwrap());
    until("web ran", || p.ran("web"));
    let key = std::fs::read_to_string(p.dir.join("key")).unwrap();
    assert_eq!(key.trim(), format!("{CANARY}."));
    let mut said = String::new();
    for command in [&["status"][..], &["doctor", "--look", "-v"], &["bug"]] {
        said.push_str(&p.doze(command).said);
    }
    assert!(!said.contains(CANARY), "{said}");
    let mut own = with_canary(&c.root);
    own.retain(|f| ![".zshrc", ".profile", "key"].iter().any(|n| f.ends_with(n)));
    assert!(own.is_empty(), "{own:?}");
}

#[test]
fn an_up_gives_it_the_terminals_environment_while_nothing_is_awake() {
    let c = Computer::new("term");
    let p = with_key(&c);
    p.up();
    p.power_loss();
    c.restarts();
    let back = p.pid();
    c.env.replace(vec![("TERMKEY", "here")]);
    let plan = p.doze(&["up", "--dry-run"]).said;
    let why = "without the environment of this terminal";
    assert!(plan.contains(why), "{plan}");
    assert_eq!(p.pid(), back);
    let said = p.up().said;
    assert!(said.contains(why), "{said}");
    let key = std::fs::read_to_string(p.dir.join("key")).unwrap();
    assert_eq!(key.trim(), ".here");
    let mine = p.pid();
    assert!(mine.is_some() && mine != back);
    p.doze(&["sleep"]);
    p.doze(&["up"]);
    assert_eq!(p.pid(), mine, "a person had started it");

    // One that is in use is not stopped for it.
    p.power_loss();
    c.restarts();
    let back = p.pid();
    drop(TcpStream::connect(("127.0.0.1", p.port)).unwrap());
    until("web ran", || p.ran("web"));
    p.doze(&["up"]);
    assert_eq!(p.pid(), back);
}

#[test]
fn a_shell_that_fails_is_said_and_the_project_is_back() {
    let c = Computer::new("nosh");
    let p = c.project("shop");
    p.up();
    p.power_loss();
    shell(&c, "exit 3");
    c.restarts();
    let why = "without the environment of your shell";
    for command in [&["status"][..], &["doctor", "--look"]] {
        let said = p.doze(command).said;
        assert!(said.contains(why), "{command:?}: {said}");
    }
    p.is_back_asleep();
}

#[test]
fn an_item_that_did_not_run_is_said_with_where_to_look() {
    let c = Computer::new("missed");
    let p = c.project("shop");
    p.up();
    p.power_loss();
    c.boot.borrow_mut().push('+');
    let look = if cfg!(target_os = "macos") {
        "System Settings, General, Login Items"
    } else {
        "systemctl --user status"
    };
    for command in [&["status"][..], &["doctor", "--look"], &["settings"]] {
        let said = p.doze(command).said;
        assert!(said.contains(look), "{command:?}: {said}");
    }
    // The person may have wanted that: an up writes no item.
    let [item] = c.items().try_into().unwrap();
    let written = std::fs::metadata(item.file()).unwrap().modified().unwrap();
    p.up();
    let now = std::fs::metadata(item.file()).unwrap().modified().unwrap();
    assert_eq!(now, written);
    assert!(!p.doze(&["settings"]).said.contains(look));
}

#[test]
fn a_project_with_its_data_elsewhere_is_said_not_to_come_back() {
    let c = Computer::new("else");
    let p = c.project("shop");
    p.write(&format!(
        "\ndata_dir = \"{}\"\n",
        c.root.join("elsewhere").display()
    ));
    let ran = p.doze(&["up"]);
    assert!(ran.ok, "{}", ran.said);
    let end = || p.doze(&["down"]);
    let said = ran.said.contains("does not come back by itself");
    let promised = ran.said.contains("your projects come back");
    assert!(end().ok);
    assert!(said && !promised, "{}", ran.said);
}

#[test]
fn settings_that_cannot_be_read_and_an_item_that_leads_nowhere_are_said() {
    let c = Computer::new("settings");
    let p = c.project("shop");
    p.up();
    let [item] = c.items().try_into().unwrap();
    item.put(&c.root.join("moved/doze")).unwrap();
    let said = p.doze(&["settings"]).said;
    assert!(said.contains("moved/doze, which is gone"), "{said}");
    std::fs::write(c.home().join("settings.json"), "{").unwrap();
    let said = p.doze(&["settings"]).said;
    assert!(said.contains("settings.json cannot be read"), "{said}");
}

/// It may be on something that is mounted late, or renamed for a while: doze does not know, and never gives it up.
#[test]
fn a_project_whose_folder_is_gone_is_tried_at_every_login() {
    let c = Computer::new("folder");
    let p = c.project("shop");
    p.up();
    p.power_loss();
    let away = c.root.join("away");
    std::fs::rename(&p.dir, &away).unwrap();
    for _ in 0..3 {
        c.restarts();
        c.login();
        let said = c.doze_in(&c.root, &["doctor", "--look"]).said;
        let lines = said.lines().filter(|l| l.contains("after the restart"));
        assert_eq!(lines.count(), 1, "{said}");
        assert!(said.contains("in its new place"), "{said}");
    }
    std::fs::rename(&away, &p.dir).unwrap();
    c.restarts();
    p.is_back_asleep();
}

/// Deleted for good: `doze doctor` names the command that ends the wait for it, and its data stays.
#[test]
fn a_project_whose_folder_was_deleted_can_be_taken_down() {
    let c = Computer::new("deleted");
    let p = c.project("my shop");
    p.up();
    let its = p.record();
    let data = its.dir().join("data/kept");
    std::fs::create_dir_all(data.parent().unwrap()).unwrap();
    std::fs::write(&data, "rows").unwrap();
    p.power_loss();
    std::fs::remove_dir_all(&p.dir).unwrap();
    c.restarts();
    let doctor = || c.doze_in(&c.root, &["doctor", "--look"]).said;
    let said = doctor();
    let command = format!("doze down -c '{}'", its.config);
    assert!(said.contains(&command), "{said}");

    let dry = c.doze_in(&c.root, &["down", "--dry-run", "-c", &its.config]);
    assert!(dry.ok, "{}", dry.said);
    assert!(
        doctor().contains("did not come back"),
        "a dry run ends nothing"
    );
    // By its folder too, as a person has it at hand.
    let folder = p.dir.to_str().unwrap();
    let ran = c.doze_in(&c.root, &["down", "-c", folder]);
    assert!(ran.ok, "{}", ran.said);
    assert!(!doctor().contains("did not come back"), "{}", doctor());
    c.restarts();
    assert!(!doctor().contains("did not come back"), "{}", doctor());
    assert_eq!(std::fs::read_to_string(&data).unwrap(), "rows");

    let none = c.doze_in(&c.root, &["down", "-c", "nowhere"]);
    assert!(
        !none.ok && none.said.contains("no doze.hcl at"),
        "{}",
        none.said
    );
}

/// Its doze.hcl went while it ran: what runs is stopped by its record.
#[test]
fn a_project_that_runs_without_its_file_can_be_taken_down() {
    let c = Computer::new("nofile");
    let p = c.project("shop");
    p.up();
    let its = p.record();
    std::fs::remove_file(p.dir.join("doze.hcl")).unwrap();
    let ran = p.doze(&["down"]);
    assert!(ran.ok && ran.said.contains("doze stopped"), "{}", ran.said);
    assert_eq!(doze_daemon::state_folder::identify(its.dir()), None);
}

/// How often web was started, in a project whose blocks write that down.
fn starts(p: &On<'_>) -> usize {
    let all = std::fs::read_to_string(p.dir.join("starts")).unwrap_or_default();
    all.lines().count()
}

/// A project whose web takes a second, back after a restart.
fn slow_and_back(c: &Computer) -> On<'_> {
    let p = c.project("shop");
    let hcl = format!(
        "app \"web\" {{\n  run = \"echo x >> starts; sleep 1; echo up | tee web.ran; exec sleep 600\"\n  port = {}\n  ready = log(\"up\")\n}}\n",
        p.port
    );
    std::fs::write(p.dir.join("doze.hcl"), hcl).unwrap();
    p.up();
    p.power_loss();
    std::fs::remove_file(p.dir.join("starts")).unwrap();
    c.restarts();
    p
}

/// Two at the same moment, each from a terminal of its own.
fn two_ups(p: &On<'_>) {
    let one = |key| p.on.start(&p.dir, &["up"], &[("TERMKEY", key)]);
    for up in [one("a"), one("b")] {
        let ran = up.end();
        assert!(ran.ok, "{}", ran.said);
    }
}

#[test]
fn two_ups_at_the_same_moment_both_end_well() {
    let c = Computer::new("two");
    let p = slow_and_back(&c);
    two_ups(&p);
    assert_eq!(starts(&p), 1);
    // The same for a doze.hcl that was edited.
    let mut hcl = std::fs::read_to_string(p.dir.join("doze.hcl")).unwrap();
    hcl.push_str("\napp \"more\" {\n  run = \"exec sleep 600\"\n}\n");
    std::fs::write(p.dir.join("doze.hcl"), hcl).unwrap();
    two_ups(&p);
    assert_eq!(starts(&p), 2);
}

/// Somebody uses the project while `doze up` waits, for an answer or for another one.
#[test]
fn an_up_stops_nothing_that_woke_meanwhile() {
    let c = Computer::new("meanwhile");
    let p = slow_and_back(&c);
    let back = p.pid();
    let run = doze_daemon::ctl::RunDir::of(p.record().dir());
    let lock = doze_daemon::ctl::StackLock::try_take(&run).unwrap();
    assert!(lock.is_some());
    let up = c.start(&p.dir, &["up"], &[]);
    // It says that it waits, and has looked by then.
    until("it waits", || up.said().contains("waiting for another"));
    drop(TcpStream::connect(("127.0.0.1", p.port)).unwrap());
    until("web starts", || starts(&p) == 1);
    // The daemon itself says no: whoever asks looked a moment ago.
    let client = doze_control::Client::socket(StackKey::new(p.record().dir()).socket());
    assert!(client.dial().unwrap().give_way().is_err());
    drop(lock);
    let ran = up.end();
    assert!(ran.ok, "{}", ran.said);
    assert_eq!((p.pid(), starts(&p)), (back, 1));
}

/// Three workers that take a moment each, beside web.
fn workers(c: &Computer) -> On<'_> {
    let p = c.project("shop");
    let worker = |name: &str| {
        format!(
            "app \"{name}\" {{\n  run = \"test -f broken && exit 3; echo x >> {name}.did; sleep 1; echo up; exec sleep 600\"\n  ready = log(\"up\")\n}}\n"
        )
    };
    p.write(&["aa", "bb", "cc"].map(worker).concat());
    p.up();
    until("all ran", || did(&p) == 3);
    p.power_loss();
    forget(&p);
    c.restarts();
    p
}

/// The computer goes off right after, while the worker still takes its time to stop.
#[test]
fn a_sleep_just_before_the_power_goes_is_remembered() {
    for (tag, args) in [("last", &["sleep"][..]), ("last1", &["sleep", "worker"])] {
        let c = Computer::new(tag);
        let p = c.project("shop");
        let hcl = std::fs::read_to_string(p.dir.join("doze.hcl")).unwrap();
        let slow = "run = \"trap '' TERM; echo up > worker.ran; sleep 600 & wait; sleep 4\"";
        let hcl = hcl.replace("run = \"echo up > worker.ran && exec sleep 600\"", slow);
        assert!(hcl.contains("trap"));
        std::fs::write(p.dir.join("doze.hcl"), hcl).unwrap();
        p.up();
        until("worker ran", || p.ran("worker"));
        let file = p.record().dir().join("run/came-back");
        let noted = || std::fs::read_to_string(&file).unwrap_or_default();
        until("it is noted", || noted().contains("ran worker"));
        let asked = c.start(&p.dir, args, &[]);
        std::thread::sleep(Duration::from_millis(1500));
        p.power_loss();
        asked.end();
        c.restarts();
        drop(TcpStream::connect(("127.0.0.1", p.port)).unwrap());
        until("web wakes", || p.ran("web"));
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!p.ran("worker"), "{args:?}: it was asleep");
    }
}

fn did(p: &On<'_>) -> usize {
    let all = ["aa", "bb", "cc"].map(|w| p.dir.join(format!("{w}.did")));
    all.iter().filter(|f| f.exists()).count()
}

fn forget(p: &On<'_>) {
    for w in ["aa", "bb", "cc"] {
        let _ = std::fs::remove_file(p.dir.join(format!("{w}.did")));
    }
}

#[test]
fn a_sleep_while_the_workers_wake_holds() {
    let c = Computer::new("sleep");
    let p = workers(&c);
    drop(TcpStream::connect(("127.0.0.1", p.port)).unwrap());
    until("the first wakes", || did(&p) == 1);
    let ran = p.doze(&["sleep"]);
    assert!(ran.ok, "{}", ran.said);
    std::thread::sleep(Duration::from_secs(3));
    let status = p.doze(&["status"]).said;
    assert!(status.contains("0 awake"), "{status}");
    assert!(did(&p) <= 1);
}

#[test]
fn a_worker_that_did_not_start_is_tried_again_after_the_next_restart() {
    let c = Computer::new("fails");
    let p = workers(&c);
    std::fs::write(p.dir.join("broken"), "").unwrap();
    drop(TcpStream::connect(("127.0.0.1", p.port)).unwrap());
    let waits = "with the first use";
    until("all were tried", || {
        !p.doze(&["status"]).said.contains(waits)
    });
    // What it writes down of them, it does a moment after.
    std::thread::sleep(Duration::from_secs(4));
    std::fs::remove_file(p.dir.join("broken")).unwrap();
    p.power_loss();
    c.restarts();
    drop(TcpStream::connect(("127.0.0.1", p.port)).unwrap());
    until("all ran", || did(&p) == 3);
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
    assert!(p.doze(&["off", "db"]).ok);
    p.power_loss();
    let shared = doze_projects::shared::key(&c.home());
    kill(shared.dir());
    // Whoever asks an engine from here on is seen.
    let place = Path::new(run);
    let engine = UnixListener::bind(doze_containers_client::socket(place)).unwrap();
    let docker = UnixListener::bind(place.join("docker.sock")).unwrap();
    engine.set_nonblocking(true).unwrap();
    docker.set_nonblocking(true).unwrap();
    c.restarts();
    p.is_back_asleep();
    assert!(p.is("db", "off") && p.is("cache", "asleep"));
    assert!(engine.accept().is_err() && docker.accept().is_err());
}
