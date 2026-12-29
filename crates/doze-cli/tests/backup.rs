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
        host.daemon_exe = Some(sb.program());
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

    /// No restore was ever done here.
    fn nothing_to_undo(&self, step: &str) {
        let undo = self.run(&["restore", "--undo", "-y"]);
        assert_ne!(undo.code, 0, "{step}: undid what never happened");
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

    /// The real program, to be killed.
    fn child(&self, args: &[&str]) -> std::process::Child {
        fixture::program::doze(&self.sb.home())
            .args(args)
            .current_dir(self.sb.project())
            .env("HOME", self.sb.home())
            .env("DOZE_ZONE", "off")
            .env("DOZE_NO_UPDATE_NOTIFIER", "1")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    }

    /// The notes of restores that are not done, as they are on the disk.
    fn restores(&self) -> Vec<String> {
        let dir = std::fs::read_dir(self.sb.home().join("restores"));
        let all = dir.into_iter().flatten().flatten().map(|e| e.path());
        all.filter(|p| p.extension().is_some_and(|x| x == "json"))
            .filter_map(|p| std::fs::read_to_string(p).ok())
            .collect()
    }

    fn note(&self) -> String {
        std::fs::read_to_string(self.data().join("note")).unwrap_or_default()
    }

    fn files(&self) -> Vec<String> {
        let dir = std::fs::read_dir(self.sb.home().join("backups/shop"));
        let mut all: Vec<String> = dir
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n != "restoring.lock")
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
    // What the undo replaced has a file of its own, and is no restore to undo.
    assert_eq!(s.files().len(), 3, "{:?}", s.files());
    s.nothing_to_undo("undone already");
    assert_eq!(s.note(), "two");
    let list = s.ok(&["backup", "--list"]);
    assert!(
        list.contains("what a restore replaced") && list.contains("2 files hold"),
        "{list}"
    );
}

/// What was there before the first of two restores was deleted by the second, though "what is there now is kept" was said.
#[test]
fn the_data_from_before_two_restores_is_there_still_and_undo_comes_to_it() {
    let Some(s) = Stack::up() else { return };
    wait_for(&s.data().join("starts"));
    let backup = |text: &str| {
        s.write(text);
        let made: serde_json::Value = serde_json::from_str(&s.ok(&["--json", "backup"])).unwrap();
        made["data"]["file"].as_str().unwrap().to_owned()
    };
    let (a, b) = (backup("a"), backup("b"));
    s.write("mine");
    let first = s.ok(&["restore", "--from", &a, "-y"]);
    let second = s.ok(&["restore", "--from", &b, "-y"]);
    s.ok(&["restore", "--undo", "-y"]);
    assert_eq!(s.note(), "a");
    s.ok(&["restore", "--undo", "-y"]);
    assert_eq!(s.note(), "mine");
    s.nothing_to_undo("both undone");
    assert!(first.contains("1 file holds"), "{first}");
    assert!(
        second.contains("2 files hold") && second.contains("before-restore-"),
        "{second}"
    );
}

/// Enough that a step of a restore lasts, and nothing that gets smaller.
fn noise() -> Vec<u8> {
    let mut n = 1_u64;
    let next = || {
        n = n
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        n.to_le_bytes()
    };
    std::iter::repeat_with(next)
        .take(1 << 21)
        .flatten()
        .collect()
}

/// One whose file goes elsewhere too; and beside an uninstall none begins.
#[test]
fn a_backup_says_that_it_is_under_way_wherever_it_goes() {
    use doze_os::copying;
    let Some(s) = Stack::up() else { return };
    let home = s.sb.home();
    let to = s.sb.root.join("copy.tar");
    let named = to.display().to_string();
    for n in 0..4 {
        std::fs::write(s.data().join(format!("noise-{n}")), noise()).unwrap();
    }
    // While doze is taken away none begins, and nothing is stopped for it.
    wait_for(&s.data().join("starts"));
    let leaves = copying::leave(&home).unwrap().unwrap();
    let starts = std::fs::read_to_string(s.data().join("starts")).unwrap();
    for args in [&["backup", "--to", &named][..], &["backup"]] {
        let ran = s.run(args);
        assert_ne!(ran.code, 0, "{args:?}");
        assert!(
            ran.stderr.contains("is being uninstalled"),
            "{}",
            ran.stderr
        );
    }
    assert!(!to.exists() && s.files().is_empty());
    let now = std::fs::read_to_string(s.data().join("starts")).unwrap();
    assert_eq!(now, starts);
    drop(leaves);
    // Killed as soon as it is seen: from then on it is in nobody's way.
    let mut child = s.child(&["backup", "--to", &named]);
    let seen = loop {
        if copying::under_way(&home) {
            break true;
        }
        if child.try_wait().unwrap().is_some() {
            break false;
        }
    };
    let _ = child.kill();
    child.wait().unwrap();
    assert!(seen && !to.exists());
    assert!(!copying::under_way(&home));
    s.ok(&["backup"]);
    let leaves = copying::leave(&home).unwrap().unwrap();
    let ran = s.run(&["restore", "--yes"]);
    assert!(ran.code != 0 && ran.stderr.contains("is being uninstalled"));
    drop(leaves);
    s.ok(&["restore", "--yes"]);
}

/// Killed outright at each of its steps, a restore leaves all of the old data or all of the new, and what uses it runs.
#[test]
fn a_restore_that_is_killed_leaves_the_old_data_or_the_new_whole() {
    let Some(s) = Stack::up() else { return };
    wait_for(&s.data().join("starts"));
    let noise = noise();
    let write = |text: &str| {
        s.write(text);
        let mut all = noise.clone();
        all.extend(text.bytes());
        std::fs::write(s.data().join("rows"), all).unwrap();
    };
    let is = || {
        let rows = std::fs::read(s.data().join("rows")).unwrap_or_default();
        let last = rows.get(noise.len()..).unwrap_or_default();
        (s.note(), String::from_utf8_lossy(last).into_owned())
    };
    write("new");
    s.ok(&["backup"]);
    let beside = |word: &str| s.data().with_file_name(format!("notes{word}"));
    let steps: [(&str, &dyn Fn() -> bool); 5] = [
        ("the old data is copied", &|| {
            s.files().iter().any(|f| f.ends_with(".part"))
        }),
        ("it is written down", &|| !s.restores().is_empty()),
        ("the new data is unpacked", &|| {
            beside(".restoring").exists()
        }),
        ("the old folder is aside", &|| beside(".replaced").exists()),
        ("it is in place", &|| {
            s.restores().iter().any(|n| n.contains("\"placed\":true"))
        }),
    ];
    let mut any_done = false;
    for (n, (step, there)) in steps.iter().enumerate() {
        write("old");
        let mut child = s.child(&["restore", "-y"]);
        let mut done = false;
        while !there() && !done {
            done = child.try_wait().unwrap().is_some();
        }
        let _ = child.kill();
        let _ = child.wait();
        // The daemon puts right what was left, and wakes what was awake.
        let from = Instant::now();
        while s.restores().iter().any(|n| n.contains("\"placed\":false")) {
            assert!(
                from.elapsed() < Duration::from_secs(30),
                "{step}: {:?}",
                s.restores()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        s.ok(&["wake", "notes"]);
        let now = is();
        assert_eq!(now.0, now.1, "{step}: half of each");
        any_done |= now.0 == "new";
        if !any_done {
            s.nothing_to_undo(step);
            assert_eq!(is().0, "old", "{step}");
        }
        // A step may be over before it is seen; one that was seen is not further than it says.
        match (n, done) {
            (0..=2, false) => assert_eq!(now.0, "old", "{step}"),
            (4, _) | (_, true) => assert_eq!(now.0, "new", "{step}"),
            _ => assert!(["old", "new"].contains(&now.0.as_str()), "{step}"),
        }
        assert!(
            !beside(".restoring").exists() && !beside(".replaced").exists(),
            "{step}"
        );
    }
    write("old");
    s.ok(&["restore", "-y"]);
    assert_eq!(is(), ("new".to_owned(), "new".to_owned()));
}

/// The file with the old data is gone, so nobody can put it back: another backup goes over it, once somebody says so.
#[test]
fn what_cannot_be_put_back_is_given_up_for_another_backup() {
    use doze_backup::note::{Held, Note};
    use doze_backup::{Place, Spot};
    let Some(s) = Stack::up() else { return };
    wait_for(&s.data().join("starts"));
    s.write("one");
    let to = s.sb.root.join("copy.tar").to_string_lossy().into_owned();
    s.ok(&["backup", "--to", &to]);
    s.ok(&["down"]);
    s.write("half");
    let note = Note {
        project: std::fs::canonicalize(s.sb.project()).unwrap(),
        stack: "shop".into(),
        kept: Some(s.sb.home().join("backups/shop/gone.tar")),
        spots: vec![Spot {
            block: "notes".into(),
            part: "data".into(),
            place: Place::Folder(s.data()),
        }],
        ..Note::default()
    };
    drop(Held::begin(&s.sb.home(), "1", note).unwrap());
    let _ = s.run(&["up"]);
    let no = s.run(&["backup"]);
    assert!(
        no.code == 1 && no.stderr.contains("half replaced"),
        "{}",
        no.stderr
    );
    for args in [&["restore", "-y"][..], &["restore", "--undo", "-y"]] {
        let no = s.run(args);
        assert!(
            no.code == 1 && no.stderr.contains("doze reset notes"),
            "{}",
            no.stderr
        );
    }
    let asked = s.run(&["restore", "--from", &to]);
    assert!(
        asked.code == 9 && asked.stderr.contains("given up"),
        "{}",
        asked.stderr
    );
    assert_eq!(s.note(), "half");
    let said = s.ok(&["restore", "--from", &to, "-y"]);
    assert!(!said.contains("--undo"), "{said}");
    assert_eq!(s.note(), "one");
    s.ok(&["wake", "notes"]);
    assert!(s.restores().is_empty(), "{:?}", s.restores());
}

/// A clone in another folder has the same stack name, and so the same shelf.
#[test]
fn a_backup_of_another_folder_is_taken_only_when_that_is_said() {
    let Some(s) = Stack::up() else { return };
    wait_for(&s.data().join("starts"));
    s.write("one");
    s.ok(&["backup"]);
    s.write("two");
    s.ok(&["restore", "-y"]);
    s.ok(&["down"]);
    // As if both had been made in another folder.
    let clone = s.sb.root.join("clone");
    std::fs::rename(s.sb.project(), &clone).unwrap();
    let project = s.sb.project();
    std::fs::create_dir_all(&project).unwrap();
    let hcl = std::fs::read_to_string(clone.join("doze.hcl")).unwrap();
    let elsewhere = clone.join("doze.hcl");
    let run = |args: &[&str]| {
        let at = elsewhere.to_string_lossy();
        s.run(&[&["--config", at.as_ref()][..], args].concat())
    };
    let undo = run(&["restore", "--undo", "-y"]);
    assert!(
        undo.code == 1 && undo.stderr.contains("in another folder"),
        "{}",
        undo.stderr
    );
    let no = run(&["restore", "-y"]);
    assert!(
        no.code == 9 && no.stderr.contains("--from"),
        "{}",
        no.stderr
    );
    let list = run(&["backup", "--list"]);
    assert!(list.stdout.contains("in another folder"), "{}", list.stdout);
    let _ = run(&["down"]);
    std::fs::write(project.join("doze.hcl"), hcl).unwrap();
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

/// A program that is not left behind, stopped where it stands, by a test that fails.
struct Killed(std::process::Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A restore was killed, and doze is putting its old data back (here this test is that doze): whoever asks for the same waits
/// until it is done, and hears what goes on.
#[test]
fn an_undo_waits_for_the_one_that_is_under_way() {
    use doze_backup::note::{Held, Note};
    use doze_backup::{Place, Spot};
    let (sb, host, _) = setup::prepare(&["project bare".to_owned()]);
    let home = sb.home();
    let kept = home.join("kept.tar");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(&kept, "").unwrap();
    let note = Note {
        project: sb.project().canonicalize().unwrap(),
        kept: Some(kept.clone()),
        spots: vec![Spot {
            block: "notes".into(),
            part: "data".into(),
            place: Place::Folder(home.join("notes")),
        }],
        ..Note::default()
    };
    let held = Held::begin(&home, "1", note).unwrap();
    let at = |end: &str| {
        let all = std::fs::read_dir(home.join("restores")).unwrap();
        let mut all = all.map(|e| e.unwrap().path());
        all.find(|p| p.extension().is_some_and(|x| x == end))
            .unwrap()
    };
    let (json, lock) = (at("json"), at("lock"));
    std::fs::write(&lock, format!("{} undo\n", std::process::id())).unwrap();
    let doze = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        std::fs::remove_file(&json).unwrap();
        std::fs::remove_file(&lock).unwrap();
        drop(held);
        // The old data is back, and its file goes last: whoever looks in between is not told to undo once more, which
        // would undo the restore before this one.
        std::thread::sleep(Duration::from_millis(400));
        std::fs::remove_file(&kept).unwrap();
    });
    let r = fixture::run(
        &sb,
        &host,
        Terminals::default(),
        false,
        &["restore", "--undo"],
    );
    assert!(doze.is_finished(), "it did not wait: {}", r.stderr);
    doze.join().unwrap();
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(
        r.stdout.contains("notes as before the restore"),
        "{}",
        r.stdout
    );
    let says = format!("is {} of notes", doze_backup::PUTTING_BACK);
    assert_eq!(r.stderr.matches(&says).count(), 1, "{}", r.stderr);
}

/// Stopped where it stands, a restore holds on to the data and does nothing, so whoever wants it hears who that is, how it
/// goes on and how it ends.
#[test]
fn a_restore_that_is_stopped_where_it_stands_is_named() {
    let Some(s) = Stack::up() else { return };
    wait_for(&s.data().join("starts"));
    std::fs::write(s.data().join("rows"), noise()).unwrap();
    s.write("new");
    s.ok(&["backup"]);
    s.write("old");
    let mut child = Killed(s.child(&["restore", "-y"]));
    while s.restores().is_empty() {
        let over = child.0.try_wait().unwrap();
        assert!(over.is_none(), "it was over too soon");
    }
    let pid = child.0.id();
    let stop = std::process::Command::new("/bin/kill")
        .args(["-STOP", &pid.to_string()])
        .status();
    assert!(stop.unwrap().success());
    // The signal is sent by then; one that is busy with the disk stops a moment later.
    let from = std::time::Instant::now();
    while !doze_os::identity::stopped(pid) {
        assert!(from.elapsed() < Duration::from_secs(20), "it never stopped");
        std::thread::sleep(Duration::from_millis(5));
    }
    let named = |r: &fixture::Ran| {
        let ways = format!("`fg` in its terminal continues it, or `kill -9 {pid}` ends it");
        let who = format!("pid {pid}, which is stopped (Ctrl-Z)");
        let said = &r.stderr;
        assert!(said.contains(&who) && said.contains(&ways), "{said}");
        assert!(!said.contains("doze on"), "{said}");
    };
    for args in [
        &["wake", "notes"][..],
        &["up"],
        &["up", "web"],
        &["restart", "notes"],
        &["restore", "--undo", "-y"],
        &["restore", "-y"],
        &["reset", "notes", "-y"],
    ] {
        let r = s.run(args);
        assert_eq!(r.code, 1, "{args:?}: {}", r.stdout);
        named(&r);
    }
    let down = s.run(&["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    named(&down);
    drop(child);
    s.ok(&["up"]);
    assert_eq!(s.note(), "old");
    assert!(s.restores().is_empty(), "{:?}", s.restores());
}

/// `quiet` writes its first data on its way out, once it is stopped for the restore: nobody was asked about that.
#[test]
fn data_that_is_written_while_it_is_stopped_is_not_replaced_unasked() {
    let Some(s) = Stack::up() else { return };
    wait_for(&s.data().join("starts"));
    let data = s.data().with_file_name("quiet");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("late"), "backed up").unwrap();
    s.ok(&["backup"]);
    s.ok(&["down"]);
    std::fs::remove_dir_all(&data).unwrap();
    let hcl = s.sb.project().join("doze.hcl");
    let text = std::fs::read_to_string(&hcl).unwrap();
    let ready = s.sb.root.join("ready");
    let writes = format!(
        r#"app "quiet" {{ run = "trap 'mkdir -p $DATA; echo mine > $DATA/late; exit 0' TERM; touch {}; while :; do sleep 0.1; done""#,
        ready.display()
    );
    let was = r#"app "quiet" { run = "exec sleep 600""#;
    assert!(text.contains(was));
    std::fs::write(&hcl, text.replace(was, &writes)).unwrap();
    s.ok(&["up"]);
    wait_for(&ready);
    let no = s.run(&["restore", "-y"]);
    assert!(
        no.code == 1 && no.stderr.contains("changed hands") && no.stderr.contains("there was none"),
        "{}",
        no.stderr
    );
    let late = std::fs::read_to_string(data.join("late")).unwrap();
    assert_eq!(late, "mine\n");
}

/// A copy of what a killed program left is what a power cut would have left: the backup says so.
#[test]
fn a_backup_of_what_had_to_be_killed_says_so() {
    let Some(s) = Stack::up() else { return };
    let hcl = s.sb.project().join("doze.hcl");
    let text = std::fs::read_to_string(&hcl).unwrap().replace(
        "app \"quiet\" { run = \"exec sleep 600\" }",
        "app \"quiet\" {\n  run = \"trap '' TERM; touch $DATA/set; while :; do sleep 0.1; done\"\n  stop_timeout = \"1s\"\n}",
    );
    assert!(text.contains("trap"));
    std::fs::write(&hcl, text).unwrap();
    s.ok(&["up"]);
    let set = s.data().with_file_name("quiet").join("set");
    wait_for(&set);
    let made: serde_json::Value = serde_json::from_str(&s.ok(&["--json", "backup"])).unwrap();
    let notes = made["data"]["notes"].to_string();
    assert!(
        notes.contains("quiet") && notes.contains("killed"),
        "{made}"
    );
    assert!(!notes.contains("notes did not"), "{made}");
}
