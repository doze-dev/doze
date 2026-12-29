//! A person's computer in a temporary folder: projects on it with the built `doze` and its real daemon, a power that goes, and
//! a restart because the test says so.

use super::program;
use doze_projects::{Project, StackKey};
use std::cell::RefCell;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// A person's computer.
pub(crate) struct Computer {
    pub(crate) root: PathBuf,
    pub(crate) boot: RefCell<String>,
    /// More of the environment of each `doze`.
    pub(crate) env: RefCell<Vec<(&'static str, &'static str)>>,
}

pub(crate) struct Ran {
    pub(crate) ok: bool,
    pub(crate) said: String,
}

/// A doze that runs.
pub(crate) struct Going {
    child: std::process::Child,
    pub(crate) said: PathBuf,
}

impl Going {
    pub(crate) fn said(&self) -> String {
        String::from_utf8_lossy(&std::fs::read(&self.said).unwrap()).into_owned()
    }

    pub(crate) fn end(mut self) -> Ran {
        let ok = self.child.wait().unwrap().success();
        let said = self.said();
        std::fs::remove_file(&self.said).unwrap();
        Ran { ok, said }
    }
}

impl Computer {
    pub(crate) fn new(tag: &str) -> Computer {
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

    pub(crate) fn home(&self) -> PathBuf {
        self.root.join(".doze")
    }

    pub(crate) fn doze_in(&self, dir: &Path, args: &[&str]) -> Ran {
        self.start(dir, args, &[]).end()
    }

    /// What it says goes to a file: another test's daemon that starts at the same moment may inherit a pipe, and would keep
    /// it open.
    pub(crate) fn start(&self, dir: &Path, args: &[&str], more: &[(&str, &str)]) -> Going {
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
    pub(crate) fn login(&self) {
        let ran = self.doze_in(&self.root, &["__after-restart"]);
        assert!(ran.ok, "{}", ran.said);
    }

    pub(crate) fn restarts(&self) {
        self.boot.borrow_mut().push('+');
        self.login();
    }

    /// A project that runs `web`, which a connection wakes, and `worker`, which none does.
    pub(crate) fn project(&self, name: &str) -> On<'_> {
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
    pub(crate) fn items(&self) -> Vec<doze_os::after_restart::Item> {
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
pub(crate) fn free() -> u16 {
    let any = TcpListener::bind("127.0.0.1:0").unwrap();
    any.local_addr().unwrap().port()
}

/// Ends the daemon of the state folder `dir` as a power loss does.
pub(crate) fn kill(dir: &Path) {
    let pid = doze_daemon::state_folder::identify(dir);
    if let Some(pid) = pid {
        let _ = doze_os::process::kill(pid);
        until("the daemon is gone", || !doze_os::process::alive(pid));
    }
}

pub(crate) fn until(what: &str, is: impl Fn() -> bool) {
    let from = Instant::now();
    while !is() {
        assert!(from.elapsed() < Duration::from_secs(20), "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A project on the computer.
pub(crate) struct On<'a> {
    pub(crate) on: &'a Computer,
    pub(crate) dir: PathBuf,
    pub(crate) port: u16,
}

impl On<'_> {
    pub(crate) fn write(&self, more: &str) {
        let hcl = format!(
            "app \"web\" {{\n  run  = \"echo up | tee web.ran && exec sleep 600\"\n  port = {}\n  ready = log(\"up\")\n}}\n\n\
             app \"worker\" {{\n  run = \"echo up > worker.ran && exec sleep 600\"\n}}\n\n\
             task \"seed\" {{\n  run = \"echo up > seed.ran\"\n}}\n{more}",
            self.port
        );
        std::fs::write(self.dir.join("doze.hcl"), hcl).unwrap();
    }

    pub(crate) fn doze(&self, args: &[&str]) -> Ran {
        self.on.doze_in(&self.dir, args)
    }

    pub(crate) fn up(&self) -> Ran {
        let ran = self.doze(&["up"]);
        assert!(ran.ok, "{}", ran.said);
        until("web ran", || self.ran("web"));
        ran
    }

    pub(crate) fn ran(&self, block: &str) -> bool {
        self.dir.join(format!("{block}.ran")).exists()
    }

    pub(crate) fn forget_what_ran(&self) {
        for block in ["web", "worker", "seed"] {
            let _ = std::fs::remove_file(self.dir.join(format!("{block}.ran")));
        }
    }

    pub(crate) fn record(&self) -> Project {
        let config = self.dir.canonicalize().unwrap().join("doze.hcl");
        let key = StackKey::for_config(&self.on.home(), &config);
        doze_projects::load(key.dir()).unwrap().expect("no record")
    }

    pub(crate) fn runs(&self) -> bool {
        doze_daemon::state_folder::identify(self.record().dir()).is_some()
    }

    pub(crate) fn power_loss(&self) {
        kill(self.record().dir());
        self.forget_what_ran();
    }

    pub(crate) fn is_back_asleep(&self) {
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

    pub(crate) fn pid(&self) -> Option<u32> {
        doze_daemon::state_folder::identify(self.record().dir())
    }

    /// What the status shows of `block`.
    pub(crate) fn is(&self, block: &str, state: &str) -> bool {
        let status = self.doze(&["status"]).said;
        status
            .lines()
            .any(|l| l.contains(block) && l.contains(state))
    }
}
