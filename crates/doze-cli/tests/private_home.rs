//! Who on the computer can read what doze keeps: nobody but the person. The real program is run, and then the modes of
//! what it made are looked at, all of them, so that a new file cannot fall out of it later.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/program.rs"]
mod program;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What the stack's program prints: a line in its log.
const SAYS: &str = "started";

struct Person {
    dir: PathBuf,
    /// `DOZE_HOME`; `None` for the default, `~/.doze`.
    home: Option<PathBuf>,
}

impl Person {
    fn new() -> Self {
        static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // In /tmp: a socket's path has to fit.
        let dir = PathBuf::from(format!("/tmp/dzp-{}-{n}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        set(&dir, 0o755);
        let project = dir.join("shop");
        std::fs::create_dir(&project).unwrap();
        set(&project, 0o755);
        Self { dir, home: None }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn stack(&self, more: &str) {
        let text = format!(
            "stack = \"shop\"\n{more}\ndefaults {{\n  names = false\n}}\n\napp \"web\" {{\n  run = \"echo {SAYS}; exec sleep 600\"\n}}\n"
        );
        std::fs::write(self.at("shop/doze.hcl"), text).unwrap();
    }

    fn doze(&self, args: &[&str]) -> std::process::Output {
        let mut doze = program::doze(&self.dir);
        doze.args(args)
            .current_dir(self.at("shop"))
            .env_remove("DOZE_HOME")
            .env("DOZE_ZONE", "off")
            .env("DOZE_NO_UPDATE_NOTIFIER", "1")
            .stdin(std::process::Stdio::null());
        if let Some(home) = &self.home {
            doze.env("DOZE_HOME", home);
        }
        doze.output().unwrap()
    }

    fn up(&self) {
        let up = self.doze(&["up"]);
        let said = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        assert!(
            up.status.success(),
            "{}\n{}",
            said(&up.stdout),
            said(&up.stderr)
        );
    }
}

impl Drop for Person {
    fn drop(&mut self) {
        // Its own daemon, whatever the test found.
        let _ = self.doze(&["down"]);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn set(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn mode(path: &Path) -> u32 {
    let meta = std::fs::symlink_metadata(path).unwrap();
    meta.permissions().mode() & 0o7777
}

/// Every file and folder under `root` that another account can reach by its modes: open itself, and every folder above
/// it, from `root` down, open to pass through.
fn reachable(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut look = vec![root.to_path_buf()];
    while let Some(path) = look.pop() {
        let meta = std::fs::symlink_metadata(&path).unwrap();
        let open = meta.permissions().mode() & 0o077;
        if meta.is_symlink() || open == 0 {
            continue;
        }
        found.push(path.strip_prefix(root).unwrap().display().to_string());
        if meta.is_dir() && open & 0o011 != 0 {
            let all = std::fs::read_dir(&path).unwrap();
            look.extend(all.map(|e| e.unwrap().path()));
        }
    }
    found.sort();
    found
}

fn ready() -> bool {
    Path::new("/bin/sh").exists()
}

#[test]
fn nothing_in_a_new_home_can_be_reached_by_another_account() {
    if !ready() {
        return;
    }
    let person = Person::new();
    person.stack("");
    person.up();
    person.doze(&["logs", "web"]);
    person.doze(&["bug"]);
    person.doze(&["down"]);
    let home = person.at(".doze");
    assert!(home.join("projects").is_dir(), "it is where doze keeps it");
    assert_eq!(reachable(&home), Vec::<String>::new());
    assert_eq!(mode(&person.dir), 0o755, "the person's own home");
}

#[test]
fn a_home_an_older_doze_left_open_is_closed_at_the_next_command() {
    let person = Person::new();
    let home = person.at(".doze");
    std::fs::create_dir(&home).unwrap();
    std::fs::write(home.join("names.json"), "{}").unwrap();
    set(&home.join("names.json"), 0o644);
    set(&home, 0o755);
    person.stack("");
    person.doze(&["status"]);
    assert_eq!(mode(&home), 0o700);
    assert_eq!(mode(&home.join("names.json")), 0o644, "one look, no walk");
}

/// `DOZE_HOME` may name an ordinary folder of the person's: its mode is theirs, and so is what they keep in it. What
/// doze makes in it is private all the same: every folder is.
#[test]
fn a_home_that_is_the_persons_own_folder_keeps_its_mode() {
    if !ready() {
        return;
    }
    let mut person = Person::new();
    let folder = person.at("work");
    std::fs::create_dir_all(folder.join("notes")).unwrap();
    set(&folder, 0o755);
    set(&folder.join("notes"), 0o755);
    person.home = Some(folder.clone());
    person.stack("");
    person.up();
    person.doze(&["down"]);
    assert_eq!(mode(&folder), 0o755);
    let folders: Vec<String> = reachable(&folder)
        .into_iter()
        .filter(|p| folder.join(p).is_dir())
        .collect();
    assert_eq!(folders, ["", "notes"]);
}

/// A project's data beside its doze.hcl: the project's folder is the person's, what doze puts in it is closed, and logs
/// an older doze left open are closed when their program runs again.
#[test]
fn a_projects_data_in_the_projects_own_folder_is_private() {
    if !ready() {
        return;
    }
    let person = Person::new();
    let project = person.at("shop");
    let logs = project.join("logs/web");
    std::fs::create_dir_all(&logs).unwrap();
    set(&project.join("logs"), 0o755);
    set(&logs, 0o755);
    std::fs::create_dir(project.join("logs/mine")).unwrap();
    set(&project.join("logs/mine"), 0o755);
    person.stack(&format!("data_dir = \"{}\"\n", project.display()));
    person.up();
    person.doze(&["down"]);
    assert_eq!(mode(&project), 0o755);
    assert!(std::fs::read_dir(&logs).unwrap().next().is_some(), "it ran");
    let open: Vec<String> = reachable(&project)
        .into_iter()
        .filter(|p| p != "doze.lock")
        .collect();
    assert_eq!(open, ["", "doze.hcl", "logs", "logs/mine"]);
}

/// A test's doze leaves the person's own home alone, by whatever name it was started: through a link, macOS gives the
/// link's path as the program's, which is in no target folder. A plain `cargo test` closed the real `~/.doze` so.
#[test]
fn a_test_does_not_close_the_persons_own_home_even_through_a_link() {
    let person = Person::new();
    let home = person.at(".doze");
    std::fs::create_dir(&home).unwrap();
    set(&home, 0o755);
    person.stack("");
    let link = person.at("bin/doze");
    std::fs::create_dir(person.at("bin")).unwrap();
    std::os::unix::fs::symlink(program::BUILT, &link).unwrap();
    for started_as in [Path::new(program::BUILT), &link] {
        let mut doze = Command::new(started_as);
        // As a test that says nothing itself starts it: what is left is cargo's variable.
        doze.args(["status"])
            .current_dir(person.at("shop"))
            .env("HOME", &person.dir)
            .env("DOZE_ZONE", "off")
            .env("DOZE_NO_UPDATE_NOTIFIER", "1")
            .env(doze_os::guard::GUARDED_HOME, &home)
            .env("CARGO_MANIFEST_DIR", env!("CARGO_MANIFEST_DIR"))
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("DOZE_HOME")
            .env_remove(doze_os::guard::UNDER_TEST);
        doze.output().unwrap();
        assert_eq!(mode(&home), 0o755, "started as {}", started_as.display());
    }
}
