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

/// An older doze did not write every setting down that this one knows: after an update nobody turned the names on or off.
#[test]
fn a_setting_that_an_older_doze_did_not_note_is_no_edit() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    w.up();
    let all = std::fs::read_to_string(w.at("settings.prints")).unwrap();
    for setting in ["names ", "tls "] {
        let less: String = (all.split_inclusive('\n'))
            .filter(|l| !l.starts_with(setting))
            .collect();
        assert_ne!(less, all, "{setting}");
        std::fs::write(w.at("settings.prints"), less).unwrap();
        let said = w.goes_on(&["sync"]);
        assert!(!said.contains("turned on or off"), "{said}");
        assert!(!said.contains("changed"), "{said}");
        let status = w.run(&["status"]).stdout;
        assert!(!status.contains("not applied"), "{status}");
    }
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

/// Following "doze up" would take away what `--var` or the shell gave, and nobody edited anything.
#[test]
fn status_does_not_say_that_a_variable_was_given() {
    if !setup::sockets() {
        return;
    }
    let mut w = World::new();
    let head = "variable \"word\" {\n  default = \"a\"\n}\n";
    w.write(&format!(
        "{head}{}",
        APPS.replace(
            "env(\"DZ_WORD\", \"none\")",
            "\"${var.word}${env(\"DZ_WORD\", \"none\")}\""
        )
    ));
    w.host.env.insert("DZ_WORD".into(), "two".into());
    let up = w.run(&["up", "--all", "--var", "word=b"]);
    assert_eq!(up.code, 0, "{}{}", up.stdout, up.stderr);
    w.host.env.clear();
    w.fails(&["sync"], "the variable word is not what it was");
    let status = w.run(&["status"]);
    assert_eq!(status.code, 0, "{}", status.stderr);
    assert!(!status.stdout.contains("not applied"), "{}", status.stdout);
    // An edit is still said, and in one line.
    w.write(&format!("{head}{APPS}"));
    let said = w.run(&["status"]).stdout;
    assert!(
        said.contains("not applied yet: web changed in doze.hcl · doze up"),
        "{said}"
    );
}

/// A stack whose `web` has the variable `word`, declared as `declared` says; and its `doze.hcl` with `more` at the end.
fn with_word(declared: &str, more: &str) -> String {
    let apps = APPS.replace("env(\"DZ_WORD\", \"none\")", "var.word");
    assert!(apps.contains("var.word"));
    format!("variable \"word\" {{\n  {declared}\n}}\n{apps}{more}")
}

/// A file of variables belongs to the project: a save of it is an edit, also where the stack has a value of the shell.
#[test]
fn a_saved_file_of_variables_is_an_edit() {
    if !setup::sockets() {
        return;
    }
    for given in [false, true] {
        let mut w = World::new();
        let two = "}\nvariable \"other\" {\n  default = \"x\"";
        let src = with_word(&format!("default = \"a\"\n{two}"), "");
        w.write(&src.replace(
            "app \"mail\" {",
            "app \"mail\" {\n  env = { A = var.other }",
        ));
        let vars = w.sb.project().join("x.auto.doze.vars");
        std::fs::write(&vars, "word = \"one\"\n").unwrap();
        if given {
            w.host.env.insert("DOZE_VAR_other".into(), "y".into());
        }
        w.up();
        w.host.env.clear();
        let quiet = w.run(&["status"]).stdout;
        assert!(!quiet.contains("not applied"), "{quiet}");
        std::fs::write(&vars, "word = \"two\"\n").unwrap();
        let said = w.run(&["status"]).stdout;
        let line = "not applied yet: the variable word is not what it was when it started (web) · doze up applies it";
        assert!(said.contains(line), "{said}");
        assert!(
            w.run(&["--json", "status"])
                .stdout
                .contains("the variable word")
        );
        assert_eq!(w.run(&["sync"]).code, w.run(&["sync", "web"]).code);
        std::fs::remove_file(&vars).unwrap();
        assert!(w.run(&["status"]).stdout.contains(line));
        // With doze.hcl edited as well it is not blamed alone.
        w.write(
            &(src.replace(
                "app \"mail\" {",
                "app \"mail\" {\n  env = { A = var.other }",
            ) + "# more\n"),
        );
        let line =
            "not applied yet: doze.hcl and the variable word changed (web) · doze up applies it";
        let said = w.run(&["status"]).stdout;
        assert!(said.contains(line), "{said}");
        let sync = w.run(&["sync"]);
        let sync = format!("{}{}", sync.stdout, sync.stderr);
        assert!(!sync.contains("web changed in doze.hcl"), "{sync}");
    }
}

/// With a value from `--var` that this shell has not, an edit is said of the block that has it, and of no other.
#[test]
fn an_edit_beside_a_given_variable_is_said_of_its_own_block() {
    if !setup::sockets() {
        return;
    }
    for declared in ["default = \"a\"", "type = string"] {
        let w = World::new();
        w.write(&with_word(declared, ""));
        let up = w.run(&["up", "--all", "--var", "word=two"]);
        assert_eq!(up.code, 0, "{}{}", up.stdout, up.stderr);
        if declared.starts_with("type") {
            // The files make nothing alone, and which block was edited is not known.
            w.write(&with_word(declared, "# a comment\n"));
            let said = w.run(&["status", "--var", "word=three"]).stdout;
            assert!(!said.contains("web changed"), "{said}");
            assert!(
                said.contains("doze.hcl was edited since it started"),
                "{said}"
            );
            continue;
        }
        w.write(&with_word(declared, "# a comment\n"));
        let said = w.run(&["status"]).stdout;
        assert!(!said.contains("not applied"), "{said}");
        w.fails(
            &["sync"],
            "the variable word is not what it was when it started (web)",
        );
        let sync = w.run(&["sync"]);
        assert!(!sync.stderr.contains("web changed"), "{}", sync.stderr);
        let edited = with_word(declared, "")
            .replace("app \"mail\" {", "app \"mail\" {\n  env = { A = \"x\" }");
        w.write(&edited);
        let said = w.run(&["status"]).stdout;
        assert!(
            said.contains("not applied yet: mail changed in doze.hcl · doze up"),
            "{said}"
        );
        w.fails(
            &["sync"],
            "mail changed in doze.hcl; the variable word is not what it was when it started (web)",
        );
    }
}

#[test]
fn status_says_that_the_file_does_not_load() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    w.up();
    w.write("app \"web\" {\n");
    let status = w.run(&["status"]);
    assert_eq!(status.code, 0, "{}", status.stderr);
    let line = "doze.hcl does not load as it is now · doze lint says why";
    let last = status.stdout.trim_end().lines().last();
    assert_eq!(last, Some(line), "{}", status.stdout);
    assert!(status.stdout.contains("mail"), "what runs is shown");
    let json = w.run(&["--json", "status"]).stdout;
    assert!(
        json.contains("\"doze.hcl does not load as it is now\""),
        "{json}"
    );
}

/// Every file under `dir` that has `text` in it.
fn with(dir: &std::path::Path, text: &str, found: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let kind = e.file_type().unwrap();
        if kind.is_dir() {
            with(&e.path(), text, found);
        } else if kind.is_file() {
            let read = std::fs::read(e.path()).unwrap_or_default();
            if String::from_utf8_lossy(&read).contains(text) {
                found.push(e.path());
            }
        }
    }
}

/// In each secret of [`with_bare_lines`].
const BARE: &str = "canary9";

/// An env file with the variable `A`, and lines that are none: an address, and the ends of pasted keys.
fn with_bare_lines(n: u32) -> String {
    format!(
        "A={n}\npostgres://admin:{BARE}{n}@db/app?sslmode=require\n{BARE}Key{n}==\nFERNET=\n{BARE}_0x{n}=\n{BARE}K{n}==\";\n"
    )
}

/// A line of an env file that is no variable is never said or written down: not of a container, nor of an app that is
/// started again for it, nor from the record of an earlier doze.
#[test]
fn a_secret_on_a_line_of_its_own_is_nowhere() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    let project = w.sb.project();
    let save = |n: u32| {
        let text = with_bare_lines(n);
        for file in ["db.env", "web.env"] {
            std::fs::write(project.join(file), &text).unwrap();
        }
    };
    save(1);
    w.write(&format!(
        "{}container \"db\" {{\n  image = \"nowhere.invalid/db:1\"\n  env_file = \"db.env\"\n}}\n",
        APPS.replace("app \"web\" {", "app \"web\" {\n  env_file = \"web.env\"")
    ));
    let up = w.run(&["up", "web", "mail"]);
    assert_eq!(up.code, 0, "{}{}", up.stdout, up.stderr);
    let mut said = String::new();
    let mut run = |args: &[&str]| {
        let ran = w.run(args);
        said += &format!("{}{}", ran.stdout, ran.stderr);
        ran.stdout + &ran.stderr
    };
    save(2);
    let line = "db.env changed (db: A, lines 2, 3, 5 and 6 (not shown, they may be secrets))";
    assert!(run(&["status"]).contains(line));
    let sync = run(&["sync"]);
    assert!(
        sync.replace('\n', " ").contains("lines 2, 3, 5 and 6"),
        "{sync}"
    );
    run(&["--json", "status"]);
    run(&["--json", "sync"]);
    run(&["lint"]);
    // The app is started for each, until that is too often: then its status says so.
    let mut n = 2;
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !run(&["--json", "status"]).contains("runs with older variables") {
        assert!(
            std::time::Instant::now() < end,
            "the app is not said to be behind"
        );
        n += 1;
        save(n);
        std::thread::sleep(std::time::Duration::from_secs(4));
    }
    run(&["why", "web"]);
    // The record of an earlier build, with the lines as names.
    let record = std::fs::read_to_string(w.at("inputs.prints")).unwrap();
    assert!(record.contains(" env_file db ="), "{record}");
    let old = format!(
        "read env_file db\n00000000 env_file db postgres://admin:{BARE}1@db/app?sslmode\n00000000 env_file db {BARE}Key1\n"
    );
    let kept: String = record
        .lines()
        .filter(|l| !l.contains(" env_file db =") && !l.ends_with(" env_file db"))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(w.at("inputs.prints"), kept + &old).unwrap();
    run(&["status"]);
    run(&["sync"]);
    run(&["up", "web"]);
    // A start writes its own.
    run(&["down"]);
    run(&["up", "web"]);
    run(&["bug"]);
    assert!(!said.contains(BARE), "{said}");
    let mut found = Vec::new();
    with(&w.sb.root, BARE, &mut found);
    found.retain(|f| f != &project.join("db.env") && f != &project.join("web.env"));
    assert_eq!(found, Vec::<PathBuf>::new());
}

/// Whoever opens a pipe waits for its writer, or takes what is meant for the program.
#[test]
fn an_env_file_that_is_a_pipe_is_not_opened() {
    if !setup::sockets() {
        return;
    }
    let w = World::new();
    w.write(&format!(
        "{APPS}container \"db\" {{\n  image = \"nowhere.invalid/postgres:18\"\n  env_file = \"db.env\"\n}}\n"
    ));
    let pipe = w.sb.project().join("db.env");
    std::fs::write(&pipe, "A=1\n").unwrap();
    let up = w.run(&["up", "web", "mail"]);
    assert_eq!(up.code, 0, "{}{}", up.stdout, up.stderr);
    std::fs::remove_file(&pipe).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    // Commands that open it are let go after a while, so that the test ends, and fails.
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(60));
        while std::fs::write(&pipe, "A=1\n").is_ok() {}
    });
    let start = std::time::Instant::now();
    for args in [
        &["lint"][..],
        &["status"],
        &["sync"],
        &["--json", "status"],
        &["up", "--dry-run"],
        &["up", "web"],
    ] {
        let ran = w.run(args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
        assert!(
            !format!("{}{}", ran.stdout, ran.stderr).contains("does not exist"),
            "{args:?}"
        );
    }
    let down = w.run(&["down"]);
    assert_eq!(down.code, 0, "{}{}", down.stdout, down.stderr);
    assert_eq!(w.run(&["status"]).code, 0);
    assert!(start.elapsed() < std::time::Duration::from_secs(50));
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
