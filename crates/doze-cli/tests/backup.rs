//! `doze backup` and `doze restore` of an app's `$DATA`, against a real daemon: there and back, the way back of that, and
//! what is refused. Containers and modules are copied by the same code (`doze-backup`), and by hand against a real engine.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Stack {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
}

impl Stack {
    /// `notes` writes a line to its `$DATA` at each start; `web` uses it, and `quiet` writes nothing.
    fn up() -> Option<Stack> {
        if !Path::new("/bin/sh").exists() || !setup::sockets() {
            return None;
        }
        let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
        host.daemon_exe = Some(PathBuf::from(env!("CARGO_BIN_EXE_doze")));
        let hcl = format!(
            r#"stack = "shop"
home = "{}"
app "notes" {{ run = "mkdir -p $DATA; echo started >> $DATA/starts; exec sleep 600" }}
app "web" {{
  run   = "exec sleep 600"
  after = [app.notes]
}}
app "quiet" {{ run = "exec sleep 600" }}
"#,
            sb.home().display()
        );
        std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
        let s = Stack { sb, host };
        s.ok(&["up"]);
        Some(s)
    }

    fn run(&self, args: &[&str]) -> fixture::Ran {
        fixture::run(&self.sb, &self.host, Terminals::default(), false, args)
    }

    fn ok(&self, args: &[&str]) -> String {
        let r = self.run(args);
        assert_eq!(r.code, 0, "{args:?}: {}\n{}", r.stdout, r.stderr);
        r.stdout
    }

    fn data(&self) -> PathBuf {
        let key = doze_projects::StackKey::for_config(
            &self.sb.home(),
            &self.sb.project().join("doze.hcl"),
        );
        key.dir().join("clusters/notes")
    }

    fn write(&self, text: &str) {
        std::fs::write(self.data().join("note"), text).unwrap();
    }

    fn note(&self) -> String {
        std::fs::read_to_string(self.data().join("note")).unwrap_or_default()
    }

    fn files(&self) -> Vec<String> {
        let dir = std::fs::read_dir(self.sb.home().join("backups/shop"));
        let mut all: Vec<String> = dir
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        all.sort();
        all
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        let _ = self.run(&["down"]);
    }
}

fn wait_for(what: &Path) {
    let from = Instant::now();
    while !what.exists() {
        assert!(
            from.elapsed() < Duration::from_secs(10),
            "{}",
            what.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_backup_is_put_back_and_that_is_undone() {
    let Some(s) = Stack::up() else { return };
    wait_for(&s.data().join("starts"));
    s.write("one");
    assert_eq!(s.run(&["restore", "-y"]).code, 1, "there is none yet");
    let made: serde_json::Value = serde_json::from_str(&s.ok(&["--json", "backup"])).unwrap();
    let data = &made["data"];
    assert_eq!(data["blocks"][0]["name"], "notes", "{made}");
    assert_eq!(data["blocks"].as_array().unwrap().len(), 1, "{made}");
    assert_eq!(data["awake_again"], serde_json::json!(["notes", "web"]));
    let file = PathBuf::from(data["file"].as_str().unwrap());
    let rights = |p: &Path| p.metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!(
        (rights(&file), rights(file.parent().unwrap())),
        (0o600, 0o700)
    );

    s.write("two");
    let asked = s.run(&["restore"]);
    assert_eq!(asked.code, 9, "{}", asked.stderr);
    assert!(asked.stderr.contains("notes: ") && asked.stderr.contains("in place of"));
    assert_eq!(s.note(), "two");
    s.ok(&["restore", "--dry-run"]);
    assert_eq!(s.note(), "two");
    let said = s.ok(&["restore", "-y"]);
    assert!(
        said.contains("notes restored from") && said.contains("--undo"),
        "{said}"
    );
    assert_eq!(s.note(), "one");
    assert_eq!(s.files().len(), 2, "{:?}", s.files());
    s.ok(&["restore", "--undo", "-y"]);
    assert_eq!(s.note(), "two");
    // What is kept is the last one's alone, and it goes both ways.
    assert_eq!(s.files().len(), 2, "{:?}", s.files());
    s.ok(&["restore", "--undo", "-y"]);
    assert_eq!(s.note(), "one");
    let list = s.ok(&["backup", "--list"]);
    assert!(list.contains("what the last restore replaced"), "{list}");
}

#[test]
fn what_does_not_fit_replaces_nothing() {
    let Some(s) = Stack::up() else { return };
    wait_for(&s.data().join("starts"));
    s.write("one");
    let to = s.sb.root.join("copy.tar");
    let named = to.to_string_lossy().into_owned();
    s.ok(&["backup", "notes", "--to", &named]);
    let there = s.run(&["backup", "--to", &named]);
    assert!(
        there.stderr.contains("is there already"),
        "{}",
        there.stderr
    );
    s.write("two");
    let from =
        |args: &[&str]| s.run(&[&["restore", "-y", "--from", named.as_str()], args].concat());
    assert_eq!(from(&["web"]).code, 1, "nothing of it is in the backup");
    assert_eq!(from(&["nobody"]).code, 4);
    let whole = std::fs::read(&to).unwrap();
    // The middle of the entry of `notes`, which is the one that is packed.
    let at = whole.windows(2).rposition(|w| w == [0x1f, 0x8b]).unwrap() + 20;
    for (n, why) in [(at, "cut short"), (0, "no backup of doze's")] {
        std::fs::write(&to, whole.get(..n).unwrap()).unwrap();
        let r = from(&[]);
        assert!(r.code == 1 && r.stderr.contains(why), "{n}: {}", r.stderr);
    }
    let mut bad = whole.clone();
    bad[at] ^= 0xff;
    std::fs::write(&to, &bad).unwrap();
    let r = from(&[]);
    assert!(
        r.code == 1 && r.stderr.contains("is damaged"),
        "{}",
        r.stderr
    );
    assert_eq!(s.note(), "two");
    std::fs::write(&to, &whole).unwrap();
    assert_eq!(from(&[]).code, 0);
    assert_eq!(s.note(), "one");
}
