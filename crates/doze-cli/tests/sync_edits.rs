//! What `doze sync` takes for an edit, with a real daemon: what a person changed that the running stack does not have, and
//! nothing else. A script that runs it every time must not fail because somebody wrote a comment, or updated doze.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "support/fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use doze_projects::StackKey;
use std::path::PathBuf;

struct World {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
    key: StackKey,
}

const APPS: &str = "app \"web\" {\n  run = \"sleep 600\"\n  env = { WORD = env(\"DZ_WORD\", \"none\") }\n}\napp \"mail\" {\n  run = \"sleep 600\"\n}\n";

impl World {
    fn new() -> World {
        let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
        host.daemon_exe = Some(sb.program());
        let key = StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
        let w = World { sb, host, key };
        w.write(APPS);
        w
    }

    fn write(&self, blocks: &str) {
        let head = format!(
            "stack = \"shop\"\nhome = \"{}\"\n",
            self.sb.home().display()
        );
        std::fs::write(self.sb.project().join("doze.hcl"), head + blocks).unwrap();
    }

    fn run(&self, args: &[&str]) -> fixture::Ran {
        fixture::run(&self.sb, &self.host, Terminals::default(), false, args)
    }

    fn up(&self) {
        let up = self.run(&["up", "--all"]);
        assert_eq!(up.code, 0, "{}{}", up.stdout, up.stderr);
    }

    /// The stack has all that somebody changed.
    fn goes_on(&self, args: &[&str]) -> String {
        let ran = self.run(args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
        assert!(ran.stdout.contains("up to date"), "{}", ran.stdout);
        ran.stdout
    }

    fn fails(&self, args: &[&str], why: &str) {
        let ran = self.run(args);
        assert_eq!(ran.code, 1, "{args:?}: {}{}", ran.stdout, ran.stderr);
        let said = ran.stderr.replace('\n', " ");
        assert!(said.contains(why), "{args:?}: {said}");
        assert!(said.contains("doze up"), "{args:?}: {said}");
    }

    fn at(&self, name: &str) -> PathBuf {
        self.key.dir().join("run").join(name)
    }

    /// The prints as a build makes them whose blocks have a field more: every one is another, of the same file.
    fn another_build_wrote_it(&self) {
        let blocks = std::fs::read_to_string(self.at("blocks.json")).unwrap();
        std::fs::write(
            self.at("blocks.json"),
            blocks.replace("\"fp\": \"", "\"fp\": \"0"),
        )
        .unwrap();
        let settings = std::fs::read_to_string(self.at("settings.prints")).unwrap();
        let settings = settings.replace("defaults ", "defaults 0");
        std::fs::write(self.at("settings.prints"), settings).unwrap();
    }
}

impl Drop for World {
    fn drop(&mut self) {
        if let Some(p) = doze_projects::daemon_pid(&self.key).filter(|p| p.alive) {
            let _ = doze_os::process::terminate(p.pid);
        }
    }
}

#[test]
fn what_changes_nothing_that_runs_is_no_edit() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    w.up();
    w.goes_on(&["sync"]);
    let spaced = APPS.replace("  run =", "  # how it runs\n\n  run     =");
    w.write(&format!("# the shop\n\n{spaced}\n"));
    for args in [&["sync"][..], &["sync", "-y"], &["sync", "web"]] {
        let said = w.goes_on(args);
        assert!(!said.contains("differs"), "{said}");
    }
    w.write(&APPS.replace("run = \"sleep 600\"\n}", "run = \"sleep 601\"\n}"));
    w.fails(&["sync"], "mail changed in doze.hcl");
    w.goes_on(&["sync", "web"]);
}

/// `doze status` says what `doze sync` does, in a line and a field, and nothing when the stack has it all.
#[test]
fn status_says_what_is_not_applied_yet() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    let status = || {
        let ran = w.run(&["status"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        ran.stdout
    };
    let field = || {
        let ran = w.run(&["--json", "status"]);
        let all: serde_json::Value = serde_json::from_str(&ran.stdout).unwrap();
        all["data"]["daemon"]["unapplied"].clone()
    };
    assert!(!status().contains("not applied"), "doze is not running");
    w.up();
    w.write(&format!("# said\n{APPS}"));
    assert!(!status().contains("not applied"), "{}", status());
    assert!(field().is_null());
    w.write(&APPS.replace("run = \"sleep 600\"\n}", "run = \"sleep 601\"\n}"));
    let said = status();
    let line = "not applied yet: mail changed in doze.hcl · doze up applies it";
    assert_eq!(said.trim_end().lines().last(), Some(line), "{said}");
    assert_eq!(field(), "mail changed in doze.hcl");
    w.up();
    assert!(!status().contains("not applied"), "{}", status());
}

/// Two builds from one folder say the same of who they are, and an older one says nothing of what it read.
#[test]
fn another_build_of_doze_is_said_and_is_no_edit() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    w.up();
    w.another_build_wrote_it();
    for args in [&["sync"][..], &["sync", "-y"], &["sync", "web"]] {
        let said = w.goes_on(args);
        assert!(
            said.contains("doze, or its set-up on this machine, changed"),
            "{said}"
        );
        assert!(!said.contains("doze.hcl differs"), "{said}");
    }
    // Beside it a block that is new is an edit.
    w.write(&format!(
        "{APPS}app \"new\" {{\n  run = \"sleep 600\"\n}}\n"
    ));
    w.fails(&["sync"], "doze.hcl");
    w.write(APPS);
    // So is one of a block that both have, though its print says nothing.
    w.write(&APPS.replace("sleep 600", "sleep 601"));
    for args in [&["sync"][..], &["sync", "-y"], &["sync", "web"]] {
        w.fails(args, "web changed");
    }
    // Without a note of what was read neither is claimed.
    std::fs::remove_file(w.at("inputs.prints")).unwrap();
    let sync = w.run(&["sync"]);
    assert_eq!(sync.code, 0, "{}{}", sync.stdout, sync.stderr);
    assert!(sync.stdout.contains("cannot tell"), "{}", sync.stdout);
    assert!(!sync.stdout.contains("up to date"), "{}", sync.stdout);
    // It starts again on this one, once.
    let up = w.run(&["up"]);
    assert_eq!(up.code, 0, "{}", up.stderr);
    assert!(up.stderr.contains("doze, or its set-up"), "{}", up.stderr);
    assert!(!w.goes_on(&["sync"]).contains("doze, or its set-up"));
}

/// The file has the same text, and a block has another value: it is the variable that is named.
#[test]
fn a_variable_that_differs_is_named_and_not_the_file() {
    if !setup::sockets() {
        return;
    }
    let mut w = World::new();
    w.up();
    w.host.env.insert("DZ_WORD".into(), "two".into());
    w.fails(&["sync"], "the variable DZ_WORD is not what it was");
    let said = w.run(&["sync"]);
    let said = format!("{}{}", said.stdout, said.stderr);
    assert!(!said.contains("changed in doze.hcl"), "{said}");
    w.goes_on(&["sync", "mail"]);
    w.host.env.clear();
    w.goes_on(&["sync"]);
    std::fs::write(w.sb.project().join(".env"), "DZ_WORD=three\n").unwrap();
    w.fails(&["sync"], ".env changed (web)");
}

/// A container gets its variables when it is made, so a save of its `env_file` waits for `doze up`; no text says a value.
/// That of an app is not said: a save starts it again by itself.
#[test]
fn an_env_file_with_other_variables_is_an_edit() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    let file = w.sb.project().join("db.env");
    let save = |text: &str| std::fs::write(&file, text).unwrap();
    save("PASS=hunter1\nHERE=1\n");
    w.write(&format!(
        "{}container \"db\" {{\n  image = \"nowhere.invalid/db:1\"\n  env_file = \"db.env\"\n  env = {{ HERE = \"mine\" }}\n}}\n",
        APPS.replace("app \"mail\" {", "app \"mail\" {\n  env_file = \"mail.env\"")
    ));
    std::fs::write(w.sb.project().join("mail.env"), "A=1\n").unwrap();
    let up = w.run(&["up", "web", "mail"]);
    assert_eq!(up.code, 0, "{}{}", up.stdout, up.stderr);
    w.goes_on(&["sync"]);
    save("# the database\nPASS='hunter1'\nHERE=2\n");
    std::fs::write(w.sb.project().join("mail.env"), "A=2\n").unwrap();
    assert!(!w.goes_on(&["sync"]).contains("env_file"));
    save("PASS=hunter2\nMORE=1\n");
    for args in [&["sync"][..], &["sync", "db"]] {
        w.fails(args, "db.env changed (db: MORE, PASS)");
        let said = w.run(args);
        let said = format!("{}{}", said.stdout, said.stderr);
        assert!(
            said.contains("~ db             db.env  MORE, PASS"),
            "{said}"
        );
        assert!(!said.contains("hunter"), "{said}");
    }
    w.goes_on(&["sync", "web"]);
    let up = w.run(&["up", "web"]);
    assert_eq!(up.code, 0, "{}{}", up.stdout, up.stderr);
    let why = "restarted the doze daemon: db.env changed (db: MORE, PASS)";
    assert!(up.stderr.contains(why), "{}", up.stderr);
    w.goes_on(&["sync"]);
}

/// doze.lock keeps the pins of modules that are in no block any more: nothing runs those.
#[test]
fn a_pin_that_no_block_has_is_nothing() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    let lock = |version: &str| {
        let text =
            format!("modules:\n    doze/aws:\n        version: {version}\n        protocol: 2\n");
        std::fs::write(w.sb.project().join("doze.lock"), text).unwrap();
    };
    lock("0.3.10");
    w.up();
    lock("0.3.11");
    for args in [&["sync"][..], &["sync", "web"]] {
        assert!(!w.goes_on(args).contains("doze.lock"));
    }
    let up = w.run(&["up"]);
    assert!(!up.stderr.contains("restarted"), "{}", up.stderr);
}
