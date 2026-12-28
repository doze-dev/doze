//! The stack's name that goes into doze.hcl with the data of a project whose folder was renamed, and out again: that it is
//! said before it is done wherever that is asked, that it is done with the data or not at all, and that the file is as it was
//! after the way back. The folders are `visits` and `guests`, and the stack is called after them.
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
use doze_projects::half_way::{Disk, Line, Of, Plan, RealDisk};
use doze_projects::moved::{Wrote, taken};
use doze_projects::{Project, StackKey};
use std::path::{Path, PathBuf};

const PERSON: Terminals = Terminals {
    stdin: true,
    stdout: true,
    stderr: true,
};

struct World {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
    here: PathBuf,
    old: StackKey,
    new: StackKey,
}

impl World {
    /// `stack`: the line of the renamed one's doze.hcl, if any.
    fn new(stack: &str) -> World {
        let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
        host.daemon_exe = Some(sb.program());
        let (there, here) = (sb.root.join("visits"), sb.root.join("guests"));
        let key = |dir: &Path| StackKey::for_config(&sb.home(), &dir.join("doze.hcl"));
        let (old, new) = (key(&there), key(&here));
        std::fs::create_dir(&there).unwrap();
        let w = World {
            sb,
            host,
            here,
            old,
            new,
        };
        w.write(&there, "");
        for args in [&["up", "notes"][..], &["down"]] {
            w.ok_in(&there, args);
        }
        w.keeps(&w.old, "mine");
        std::fs::rename(&there, &w.here).unwrap();
        w.write(&w.here, stack);
        w
    }

    fn write(&self, dir: &Path, stack: &str) {
        let hcl = format!(
            "home = \"{}\"\n{stack}app \"notes\" {{\n  run = \"sleep 600\"\n}}\ncontainer \"db\" {{\n  image = \"postgres:18\"\n}}\n",
            self.sb.home().display()
        );
        std::fs::write(dir.join("doze.hcl"), hcl).unwrap();
    }

    /// The app has `file`, and the container kept data.
    fn keeps(&self, key: &StackKey, file: &str) {
        let clusters = key.dir().join("clusters");
        std::fs::create_dir_all(clusters.join("db")).unwrap();
        std::fs::create_dir_all(clusters.join("notes")).unwrap();
        std::fs::write(clusters.join("notes").join(file), "kept").unwrap();
        std::fs::write(clusters.join("db/first-start.json"), "{}").unwrap();
    }

    fn run_in(&self, term: Terminals, dir: &Path, args: &[&str]) -> fixture::Ran {
        fixture::run_in(&self.sb, &self.host, term, false, dir, args)
    }

    fn run(&self, args: &[&str]) -> fixture::Ran {
        self.run_in(Terminals::default(), &self.here, args)
    }

    fn ok_in(&self, dir: &Path, args: &[&str]) -> String {
        let ran = self.run_in(Terminals::default(), dir, args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
        format!("{}{}", ran.stdout, ran.stderr).replace('\n', " ")
    }

    fn ok(&self, args: &[&str]) -> String {
        self.ok_in(&self.here, args)
    }

    fn refused(&self, args: &[&str]) -> String {
        let ran = self.run(args);
        assert_ne!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
        format!("{}{}", ran.stdout, ran.stderr).replace('\n', " ")
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.here.join("doze.hcl")).unwrap()
    }

    fn has_mine(&self) -> bool {
        self.new.dir().join("clusters/notes/mine").exists()
    }

    /// The name that the container started under last.
    fn db_under(&self) -> String {
        let places = std::fs::read(self.new.dir().join("run/places.json")).unwrap();
        let places: serde_json::Value = serde_json::from_slice(&places).unwrap();
        let all = places["db:stacks"].as_str().unwrap();
        all.rsplit(',').next().unwrap().to_owned()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        for key in [&self.old, &self.new] {
            if let Some(p) = doze_projects::daemon_pid(key).filter(|p| p.alive) {
                let _ = doze_os::process::terminate(p.pid);
            }
        }
    }
}

const TAKE: &[&str] = &["up", "notes", "--take-data"];
const BACK: &[&str] = &["up", "notes", "--give-data-back"];
const VISITS: &str = "stack = \"visits\"";

/// However the name stood in the file, it stands there again, character for character.
#[test]
fn the_way_back_gives_the_file_as_it_was() {
    if !setup::sockets() {
        return;
    }
    for stack in [
        "",
        "\n",
        "stack = \"gu\\u0065sts\" # ours\n",
        "stack=\"guests\"\n\n",
    ] {
        let w = World::new(stack);
        let before = w.file();
        let said = w.ok(TAKE);
        assert!(w.file().contains("\"visits\""), "{}", w.file());
        assert!(said.contains("commit it only if"), "{said}");
        w.ok(&["down"]);
        let said = w.ok(BACK);
        assert!(said.contains("The stack starts with nothing"), "{said}");
        assert_eq!(w.file(), before);
        assert_eq!(w.db_under(), "guests");
    }
}

/// The person wrote the name, so it stays when the data goes back, and what the containers have with it.
#[test]
fn the_way_back_says_that_containers_keep_theirs_under_a_name_that_stays() {
    if !setup::sockets() {
        return;
    }
    let w = World::new("stack = \"visits\"\n");
    w.ok(TAKE);
    w.ok(&["down"]);
    let said = w.ok(BACK);
    assert!(!said.contains("The stack starts with nothing"), "{said}");
    for word in [
        "Its apps, services and modules start with nothing",
        "its containers go on with the data they have",
        "the stack's name, visits",
    ] {
        assert!(said.contains(word), "{word}: {said}");
    }
    assert_eq!(w.db_under(), "visits");
}

#[test]
fn a_dry_run_shows_the_take_and_the_write_and_does_neither() {
    if !setup::sockets() {
        return;
    }
    let w = World::new("");
    let before = w.file();
    let dry = w.ok(&["up", "--take-data", "--dry-run"]);
    let (take, write) = (
        dry.find("take over the data"),
        dry.find(&format!("write {VISITS}")),
    );
    assert!(take.is_some() && write > take, "{dry}");
    let applies = "doze up --take-data applies this";
    assert!(dry.contains(applies), "{dry}");
    assert!(w.file() == before && w.old.dir().exists() && !w.has_mine());
    w.ok(TAKE);
    w.ok(&["down"]);
    let after = w.file();
    let dry = w.ok(&["up", "--give-data-back", "--dry-run"]);
    assert!(
        dry.contains("give the data back") && dry.contains(&format!("take {VISITS} out")),
        "{dry}"
    );
    assert!(w.file() == after && w.has_mine());
}

/// The name comes from somewhere: it is changed there, and what the file says stays.
#[test]
fn a_name_that_a_variable_gives_is_changed_where_that_is() {
    if !setup::sockets() {
        return;
    }
    let w = World::new("stack = env(\"DZ_NAME\", \"guests\")\n");
    let before = w.file();
    let said = w.refused(TAKE);
    assert!(said.contains("put DZ_NAME=visits in .env"), "{said}");
    assert!(!said.contains(VISITS), "{said}");
    assert!(w.old.dir().exists() && !w.has_mine());
    std::fs::write(w.here.join(".env"), "DZ_NAME=visits\n").unwrap();
    w.ok(TAKE);
    assert!(w.has_mine() && w.db_under() == "visits");
    assert_eq!(w.file(), before);
}

/// Of several each that would write says it, to a person and to a script.
#[test]
fn each_of_several_says_what_it_writes() {
    if !setup::sockets() {
        return;
    }
    let mut w = World::new("");
    let gone = StackKey::new(w.sb.home().join("projects/gone-12345678"));
    w.keeps(&gone, "other");
    let config = w.sb.root.join("no-such/doze.hcl");
    doze_projects::update(gone.dir(), |p| {
        p.config = config.to_string_lossy().into_owned();
        p.name = "guests".into();
    })
    .unwrap();
    let writes = format!("writes `{VISITS}` in doze.hcl");
    let once = |said: &str| assert_eq!(said.matches(&writes).count(), 1, "{said}");
    once(&w.refused(&["up"]));
    once(&w.refused(&["up", "--take-data"]));
    w.host.answers.borrow_mut().push_back(String::new());
    let asked = w.run_in(PERSON, &w.here, &["up"]);
    once(&asked.stderr.replace('\n', " "));
    w.host.at_question = None;
    w.ok(&["up", "notes", &format!("--take-data={}", w.old.slug())]);
    assert!(w.has_mine() && w.file().contains(VISITS));
}

/// The project ran under its new name meanwhile: what its containers kept is there still, and nothing here shows it.
#[test]
fn what_was_kept_under_the_new_name_is_said() {
    if !setup::sockets() {
        return;
    }
    let w = World::new("");
    w.ok(&["up", "notes", "--start-empty"]);
    w.ok(&["down"]);
    w.keeps(&w.new, "since");
    let said = w.ok(TAKE);
    for word in ["as the stack guests", "its backups", "--give-data-back"] {
        assert!(said.contains(word), "{word}: {said}");
    }
    w.ok(&["down"]);
    w.ok(BACK);
    assert!(w.db_under() == "guests" && w.new.dir().join("clusters/notes/since").exists());
}

/// The file is changed as doze does it, and then doze is killed.
struct Killed(std::cell::Cell<bool>);

fn put(file: &Path, wrote: &Wrote, line: Line) -> Result<(), String> {
    use doze_config::stack_line::{undo, write};
    let text = std::fs::read_to_string(file).unwrap();
    let new = match line {
        Line::In => write(&text, &wrote.name).unwrap().text,
        Line::Out => {
            let how = (wrote.before.as_deref(), wrote.added.as_deref());
            undo(&text, &wrote.name, how).unwrap().unwrap().text
        }
    };
    std::fs::write(file, new).map_err(|e| e.to_string())
}

const REAL: RealDisk = RealDisk(put);

fn killed() -> std::io::Error {
    std::io::Error::other("killed")
}

impl Disk for Killed {
    fn rename(&self, _: &Path, _: &Path) -> std::io::Result<()> {
        Err(killed())
    }
    fn write(&self, file: &Path, text: &[u8]) -> std::io::Result<()> {
        REAL.write(file, text)
    }
    fn remove(&self, _: &Path) -> std::io::Result<()> {
        Err(killed())
    }
    fn record(&self, _: &Path, _: &dyn Fn(&mut Project)) -> Result<(), doze_projects::Error> {
        Err(doze_projects::Error::Io(killed()))
    }
    fn line(&self, file: &Path, wrote: &Wrote, line: Line) -> Result<(), String> {
        // Not taken back again: a killed doze does not get to that.
        match self.0.replace(true) {
            true => Err("killed".into()),
            false => REAL.line(file, wrote, line),
        }
    }
}

/// The take of the old data, with the name that goes into doze.hcl for it.
fn take(w: &World, config: &Path) -> Plan {
    let new = doze_config::stack_line::write(&w.file(), "visits").unwrap();
    let wrote = Wrote {
        name: "visits".into(),
        before: new.before,
        added: new.added,
    };
    let old = doze_projects::load(w.old.dir()).unwrap().unwrap();
    let here = Of {
        dir: w.new.dir(),
        config,
        stack: "visits",
    };
    Plan::take(&old, here).having(Some((config.to_path_buf(), wrote)))
}

/// Between the stop and the same command another project started with the data, or with the name: it is asked again, and
/// what is said to do is a way out.
#[test]
fn a_take_that_is_gone_on_with_leaves_what_became_anothers() {
    if !setup::sockets() {
        return;
    }
    for (folder, stack, why) in [
        ("visits", "", "another project uses that data now, and runs"),
        ("other", "stack = \"visits\"\n", "another project's by now"),
    ] {
        let w = World::new("");
        let config = w.here.join("doze.hcl");
        let plan = take(&w, &config);
        let killed = Killed(false.into());
        plan.run(&killed, &[], Default::default()).unwrap_err();
        let other = w.sb.root.join(folder);
        std::fs::create_dir(&other).unwrap();
        w.write(&other, stack);
        w.ok_in(&other, &["up", "notes"]);
        let key = StackKey::for_config(&w.sb.home(), &other.join("doze.hcl"));
        let runs = || doze_projects::daemon_pid(&key).is_some_and(|p| p.alive);
        if folder == "other" {
            // The name is its own when its container has data, whether it runs or not.
            w.ok_in(&other, &["down"]);
            w.keeps(&key, "theirs");
        }
        let ran = runs();
        for args in [TAKE, &["up", "--take-data", "--dry-run"]] {
            let said = w.refused(args);
            for word in [why, "nothing was moved", "doze up --start-empty"] {
                assert!(said.contains(word), "{args:?}, {word}: {said}");
            }
            let file = plan.file();
            let file = file.file_name().unwrap().to_str().unwrap();
            assert!(said.contains(&format!("/{file}")), "{args:?}: {said}");
            assert!(w.old.dir().exists() && !w.has_mine(), "{args:?}");
        }
        assert_eq!(runs(), ran, "{folder}");
        assert_eq!(ran, folder == "visits");
        // Without the data: the line goes, and the plan.
        w.write(&w.here, "");
        std::fs::remove_file(plan.file()).unwrap();
        w.ok(&["up", "notes", "--start-empty"]);
        assert!(!w.has_mine() && w.old.dir().join("clusters/notes/mine").exists());
        w.ok(&["down"]);
        w.ok_in(&other, &["down"]);
    }
}

/// Between the file and the first folder: nothing starts with the one and not the other, and the same command ends it.
#[test]
fn a_stop_after_the_file_was_changed_is_gone_on_with() {
    if !setup::sockets() {
        return;
    }
    let w = World::new("");
    let (before, config) = (w.file(), w.here.join("doze.hcl"));
    for args in [TAKE, BACK] {
        let takes = args == TAKE;
        let plan = match takes {
            true => take(&w, &config),
            false => {
                let here = Of {
                    dir: w.new.dir(),
                    config: &config,
                    stack: "guests",
                };
                let taken = taken(w.new.dir()).unwrap();
                let wrote = taken.wrote.clone().unwrap();
                Plan::give_back(taken, here).having(Some((config.clone(), wrote)))
            }
        };
        let killed = Killed(false.into());
        plan.run(&killed, &[], Default::default()).unwrap_err();
        assert_eq!(w.file().contains(VISITS), takes, "{}", w.file());
        for other in [&["up"][..], &["run", "--", "true"], &["-y", "up", "notes"]] {
            let said = w.refused(other);
            assert!(said.contains(args[2]), "{other:?}: {said}");
            assert!(said.contains("goes with the data"), "{other:?}: {said}");
        }
        let said = w.ok(args);
        let old = w.old.slug();
        assert_eq!(said.matches(old.as_str()).count(), 1, "{said}");
        w.ok(&["down"]);
        assert_eq!(w.has_mine(), takes);
        assert_eq!(w.db_under(), if takes { "visits" } else { "guests" });
        assert_eq!(w.file().matches("stack =").count(), usize::from(takes));
    }
    assert_eq!(w.file(), before);
}

/// Two commands at once: one line, one take.
#[test]
fn of_two_at_once_one_writes_the_name() {
    if !setup::sockets() {
        return;
    }
    for _ in 0..3 {
        let w = World::new("");
        let go = |args: &[&str]| {
            std::process::Command::new(w.sb.program())
                .args(args)
                .current_dir(&w.here)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        };
        for (args, lines) in [(TAKE, 1), (BACK, 0)] {
            let both = [go(args), go(args)].map(|c| c.wait_with_output().unwrap());
            let words = both.map(|o| String::from_utf8_lossy(&o.stderr).into_owned());
            assert_eq!(w.file().matches(VISITS).count(), lines, "{words:?}");
            let did = ["wrote stack", "took stack"][1 - lines];
            let did = words.iter().filter(|s| s.contains(did)).count();
            assert_eq!(did, 1, "{words:?}");
            assert_eq!(w.has_mine(), lines == 1, "{words:?}");
            w.ok(&["down"]);
        }
    }
}
