//! What `doze restore` says to do when a backup cannot go back as things are, done to the letter: with a real database in a
//! real containers engine, for a container of the project's own, a shared one that it alone uses, and one that another
//! project uses too. In the end every project reads the rows of the backup. Run by hand against a throwaway engine, never
//! one in use:
//!
//! ```sh
//! doze-containerd --data $D/data --run $D/run --assets $SET --no-names --idle-exit-secs never &
//! DOZE_STEPS_RUN=$D/run cargo test -p doze-cli --test restore_steps_by_hand -- --ignored --nocapture
//! ```
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stdout
)]

#[path = "support/fixture.rs"]
mod fixture;

use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const OLD: &str = "postgres:16-alpine";
const NEW: &str = "postgres:17-alpine";

struct World {
    sandbox: fixture::Sandbox,
    port: u16,
    /// Its name among the shared containers; empty: it is each project's own.
    shared: &'static str,
    /// The first is where the restore is typed.
    projects: &'static [&'static str],
}

impl Drop for World {
    fn drop(&mut self) {
        for p in self.projects {
            let _ = self.command(p, &["down"]).output();
        }
        // The engine keeps the volume, and the next run would find it.
        let _ = self.command(self.projects[0], &self.reset_said()).output();
        let _ = self.command(self.projects[0], &["down"]).output();
        let key = doze_projects::shared::key(&self.home());
        if let Some(p) = doze_projects::daemon_pid(&key).filter(|p| p.alive) {
            let _ = doze_os::process::terminate(p.pid);
            for _ in 0..200 {
                if !doze_os::process::alive(p.pid) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

impl World {
    fn new(shared: &'static str, projects: &'static [&'static str]) -> World {
        let sandbox = fixture::Sandbox::new("steps");
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        let w = World {
            sandbox,
            port,
            shared,
            projects,
        };
        for p in projects {
            std::fs::create_dir_all(w.sandbox.root.join(p)).unwrap();
            w.has(p, OLD);
        }
        w
    }

    fn home(&self) -> PathBuf {
        self.sandbox.home()
    }

    fn has(&self, project: &str, image: &str) {
        let shared = match self.shared {
            "" => String::new(),
            name => format!("  shared = true\n  shared_name = \"{name}\"\n"),
        };
        let hcl = format!(
            "stack = \"{project}\"\ndefaults {{\n  names = false\n}}\ncontainer \"db\" {{\n  image = \"{image}\"\n  port = 5432\n  host_port = {}\n{shared}  env = {{ POSTGRES_HOST_AUTH_METHOD = \"trust\" }}\n  ready_timeout = \"300s\"\n  volume \"data\" {{ path = \"/var/lib/postgresql/data\" }}\n}}\n",
            self.port
        );
        std::fs::write(self.sandbox.root.join(project).join("doze.hcl"), hcl).unwrap();
    }

    fn command(&self, project: &str, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_doze"));
        c.args(args)
            .current_dir(self.sandbox.root.join(project))
            .env("DOZE_HOME", self.home())
            .env("HOME", self.home())
            .env(
                "DOZE_CONTAINERS_RUN",
                std::env::var("DOZE_STEPS_RUN").unwrap(),
            )
            .env("DOZE_NO_UPDATE_NOTIFIER", "1")
            .env_remove("CI")
            .stdin(Stdio::null());
        c
    }

    fn doze(&self, project: &str, args: &[&str]) -> (bool, String) {
        let out = self.command(project, args).output().unwrap();
        let said = [out.stdout, out.stderr].concat();
        let said = String::from_utf8_lossy(&said).into_owned();
        println!("{project}$ doze {}\n{said}", args.join(" "));
        (out.status.success(), said)
    }

    fn ok(&self, project: &str, args: &[&str]) {
        let (ok, said) = self.doze(project, args);
        assert!(ok, "{project}: doze {args:?}: {said}");
    }

    /// As a person types it at a terminal, who says yes to what is asked.
    fn typed(&self, project: &str, line: &str) {
        let args: Vec<String> = line.split(' ').map(|a| self.whole(a)).collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut pty = doze_os::pty::open().unwrap();
        let mut c = self.command(project, &args);
        c.stdin(pty.terminal.try_clone().unwrap())
            .stdout(pty.terminal.try_clone().unwrap())
            .stderr(pty.terminal.try_clone().unwrap());
        pty.controller.write_all(b"y\n").unwrap();
        let mut child = c.spawn().unwrap();
        drop(c);
        drop(pty.terminal);
        let mut all = Vec::new();
        let _ = pty.controller.read_to_end(&mut all);
        let ok = child.wait().unwrap().success();
        let drawn = String::from_utf8_lossy(&all).into_owned();
        println!("{project}$ doze {line}\n{drawn}");
        assert!(ok, "{project}: doze {line}: {drawn}");
    }

    /// What a shell makes of `~`.
    fn whole(&self, arg: &str) -> String {
        match arg.strip_prefix('~') {
            Some(rest) => format!("{}{rest}", self.home().display()),
            None => arg.to_owned(),
        }
    }

    /// The refusal of `doze <args>` here, as a program reads it.
    fn refusal(&self, args: &[&str]) -> (String, String) {
        let args = [&["--json", "-y"], args].concat();
        let (ok, said) = self.doze(self.projects[0], &args);
        assert!(!ok, "{args:?} was done: {said}");
        let json = said.get(said.find('{').unwrap()..=said.rfind('}').unwrap());
        let v: serde_json::Value = serde_json::from_str(json.unwrap()).unwrap();
        let fix = v["error"]["fix"].as_str().unwrap_or_default().to_owned();
        (v["error"].to_string(), fix)
    }

    fn query(&self, sql: &str) -> String {
        for _ in 0..600 {
            match ask(self.port, sql) {
                Ok(said) if !said.is_empty() && !said.contains("the database system is") => {
                    return said;
                }
                _ => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        panic!("the database never took a query: {sql}");
    }

    fn write(&self, word: &str) {
        let made = "create table if not exists t (w text)";
        self.query(made);
        let said = self.query(&format!("insert into t values ('{word}')"));
        assert!(said.contains("INSERT"), "{said}");
    }

    fn holds(&self, word: &str, version: &str) {
        let said = self.query("select 'holds-' || w from t");
        let words: Vec<&str> = said.matches("holds-").collect();
        assert!(said.contains(&format!("holds-{word}")), "{said}");
        assert_eq!(words.len(), 1, "{said}");
        let said = self.query("select 'is-' || current_setting('server_version')");
        assert!(said.contains(&format!("is-{version}")), "{said}");
    }

    /// Does each of `steps`, and nothing else.
    fn follow(&self, steps: &str) {
        let here = self.projects[0];
        let mut dumped = None;
        for step in steps.replace(", then doze ", " · doze ").split(" · ") {
            println!("== {step}");
            let theirs: Vec<&str> = self.projects[1..].to_vec();
            let both = step.contains("here and in ") || !step.contains(" in market");
            let mut of = if step.contains(" in market") {
                theirs
            } else {
                vec![]
            };
            if both {
                of.insert(0, here);
            }
            if let Some(rest) = step.strip_prefix("image = \"") {
                let image = rest.split('"').next().unwrap();
                of.iter().for_each(|p| self.has(p, image));
            } else if step.starts_with("a dump") {
                let said = self.query("select 'holds-' || w from t");
                let word = said.split("holds-").nth(1).unwrap();
                let end = word.find(|c: char| !c.is_ascii_alphanumeric()).unwrap();
                dumped = Some(word[..end].to_owned());
            } else if step == "the dump into it" {
                self.write(dumped.as_ref().unwrap());
            } else {
                let line = step.strip_prefix("doze ").unwrap();
                let line = line.split(" here and in ").next().unwrap();
                let line = line.split(',').next().unwrap();
                let line = line.split(" in market").next().unwrap();
                of.iter().for_each(|p| self.typed(p, line));
            }
        }
    }

    fn reset_said(&self) -> Vec<&str> {
        match self.shared {
            "" => vec!["reset", "db", "-y"],
            name => vec!["containers", "reset", name, "-y"],
        }
    }

    fn reset(&self) {
        self.ok(self.projects[0], &self.reset_said());
    }

    fn every(&self, args: &[&str]) {
        self.projects.iter().for_each(|p| self.ok(p, args));
    }
}

fn ask(port: u16, sql: &str) -> std::io::Result<String> {
    let mut c = TcpStream::connect(("127.0.0.1", port))?;
    c.set_read_timeout(Some(Duration::from_secs(60)))?;
    let hello = b"\x00\x03\x00\x00user\0postgres\0\0";
    let len = |n: usize| u32::try_from(n + 4).unwrap().to_be_bytes();
    c.write_all(&[&len(hello.len())[..], hello].concat())?;
    let body = [sql.as_bytes(), b"\0"].concat();
    c.write_all(&[b"Q", &len(body.len())[..], &body].concat())?;
    c.write_all(&[b"X", &len(0)[..]].concat())?;
    let mut out = Vec::new();
    c.read_to_end(&mut out)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// The steps among the notes of a refusal, an error as `--json` gives it.
fn to_move_over(why: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(why).unwrap();
    let mut notes = v["notes"].as_array().unwrap().iter();
    let steps = notes.find_map(|n| Some(n.as_str()?.split_once("To move over: ")?.1.to_owned()));
    steps.unwrap()
}

fn steps_work(w: &World) {
    let here = w.projects[0];
    w.every(&["up"]);
    w.write("sixteen");
    let to = w.sandbox.root.join("b16.tar").display().to_string();
    w.ok(here, &["backup", "db", "--to", &to]);
    // On to 17, with other data.
    w.every(&["down"]);
    w.reset();
    w.projects.iter().for_each(|p| w.has(p, NEW));
    match w.projects.len() {
        1 => w.ok(here, &["up"]),
        _ => {
            w.ok(here, &["up", "--change-shared"]);
            w.ok(w.projects[1], &["up"]);
        }
    }
    w.write("seventeen");
    let from = ["restore", "--from", to.as_str(), "--shared", "db"];
    // The data is of 16, and it is to go on under 17.
    let (why, _) = w.refusal(&from);
    w.follow(&to_move_over(&why));
    w.holds("sixteen", "17");
    // doze.hcl has 16 again, and 17 runs.
    w.query("update t set w = 'later'");
    w.has(here, OLD);
    let (_, fix) = w.refusal(&from);
    w.follow(&fix);
    w.holds("sixteen", "16");
    // What that replaced is of 17, whatever doze.hcl said by then.
    let (why, _) = w.refusal(&["restore", "--undo", "--shared", "db"]);
    assert!(why.contains(&format!("is of {NEW}")), "{why}");
    w.follow(&to_move_over(&why));
    w.holds("later", "16");
    let kept = Path::new(&to).exists();
    assert!(kept, "the backup is still there");
}

#[test]
#[ignore = "needs a throwaway containers engine: see the comment"]
fn of_a_container_of_its_own() {
    steps_work(&World::new("", &["shop"]));
}

#[test]
#[ignore = "needs a throwaway containers engine: see the comment"]
fn of_a_shared_one_that_it_alone_uses() {
    steps_work(&World::new("stepsone", &["shop"]));
}

#[test]
#[ignore = "needs a throwaway containers engine: see the comment"]
fn of_a_shared_one_that_another_project_uses_too() {
    steps_work(&World::new("stepstwo", &["shop", "market"]));
}
