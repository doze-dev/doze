//! A project whose folder was moved, with containers: they keep their data in the containers engine, under the stack's name,
//! which is the folder's where doze.hcl does not say it. Taking the data over takes theirs too, and the way back is whole.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use doze_projects::StackKey;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

const PERSON: Terminals = Terminals {
    stdin: true,
    stdout: true,
    stderr: true,
};
const NOBODY: Terminals = Terminals {
    stdin: false,
    stdout: false,
    stderr: false,
};

struct World {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
    old: StackKey,
    here: PathBuf,
    new: StackKey,
}

/// What doze.hcl says of the stack's name in the old folder and in the new one, and whether its container had a volume.
#[derive(Debug, Clone, Copy)]
struct Case {
    then: Option<&'static str>,
    now: Option<&'static str>,
    volume: bool,
}

impl Case {
    /// The folders are `visits` and `guests`.
    fn was(&self) -> &'static str {
        self.then.unwrap_or("visits")
    }

    fn is(&self) -> &'static str {
        self.now.unwrap_or("guests")
    }

    /// What taking the data over writes.
    fn writes(&self) -> bool {
        self.volume && self.was() != self.is()
    }
}

fn hcl(home: &Path, name: Option<&str>) -> String {
    let name = name.map_or_else(String::new, |n| format!("stack = \"{n}\" # ours\n"));
    format!(
        "# visits, and who made them\n\n{name}home  = \"{}\"\n\n# the app\napp \"notes\" {{\n  run = \"touch $DATA/up; \
         while :; do sleep 0.1; done\"\n}}\n\ncontainer \"db\" {{\n  image = \"postgres:18\"\n  port  = 7799 # mine\n}}\n",
        home.display()
    )
}

impl World {
    fn new(case: Case) -> Option<World> {
        if !Path::new("/bin/sh").exists() || !setup::sockets() {
            return None;
        }
        let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
        host.daemon_exe = Some(sb.program());
        let (there, here) = (sb.root.join("visits"), sb.root.join("guests"));
        std::fs::create_dir(&there).unwrap();
        std::fs::write(there.join("doze.hcl"), hcl(&sb.home(), case.then)).unwrap();
        let old = StackKey::for_config(&sb.home(), &there.join("doze.hcl"));
        for args in [&["up", "notes"][..], &["down"]] {
            let ran = fixture::run_in(&sb, &host, NOBODY, false, &there, args);
            assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
        }
        std::fs::write(clusters(&old).join("notes/mine"), "kept").unwrap();
        // As doze notes it of a container that ran: what its volume is, or that it has none.
        let db = clusters(&old).join("db");
        std::fs::create_dir_all(&db).unwrap();
        let (file, note) = match case.volume {
            true => ("first-start.json", "{}".to_owned()),
            false => (
                "last-container.json",
                format!("{{\"id\": \"x\", \"container\": \"{}-db\"}}", case.was()),
            ),
        };
        std::fs::write(db.join(file), note).unwrap();
        std::fs::rename(&there, &here).unwrap();
        std::fs::write(here.join("doze.hcl"), hcl(&sb.home(), case.now)).unwrap();
        let new = StackKey::for_config(&sb.home(), &here.join("doze.hcl"));
        Some(World {
            sb,
            host,
            old,
            here,
            new,
        })
    }

    fn run(&self, term: Terminals, args: &[&str]) -> fixture::Ran {
        fixture::run_in(&self.sb, &self.host, term, false, &self.here, args)
    }

    fn answer(&self, with: &str) {
        self.host.answers.borrow_mut().push_back(with.to_owned());
    }

    fn down(&self) {
        let down = self.run(NOBODY, &["down"]);
        assert_eq!(down.code, 0, "{}", down.stderr);
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.here.join("doze.hcl")).unwrap()
    }

    /// The name that the container `db` of this stack started under last.
    fn db_under(&self) -> String {
        let places = std::fs::read(self.new.dir().join("run/places.json")).unwrap();
        let places: serde_json::Value = serde_json::from_slice(&places).unwrap();
        let all = places["db:stacks"].as_str().unwrap();
        all.rsplit(',').next().unwrap().to_owned()
    }

    fn has_mine(&self) -> bool {
        clusters(&self.new).join("notes/mine").exists()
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

fn clusters(key: &StackKey) -> PathBuf {
    key.dir().join("clusters")
}

/// How the stack was called in doze.hcl and is now: the same, by its folder or by the file, or not.
const NAMES: [(Option<&str>, Option<&str>); 6] = [
    (None, None),
    (None, Some("guests")),
    (Some("shop"), None),
    (Some("shop"), Some("guests")),
    (None, Some("visits")),
    (Some("shop"), Some("shop")),
];

#[test]
fn a_person_who_takes_the_data_over_takes_the_containers_data_too_and_back() {
    table(true, false);
}

#[test]
fn a_script_that_takes_the_data_over_does_the_same() {
    table(false, false);
}

#[test]
fn data_that_is_here_already_is_set_aside_and_comes_back() {
    table(false, true);
}

/// Every state there is: how the stack was and is called, whether its container kept data, whether the project has data here
/// by now, and whether a person or a script says it. One question at most, all of the data, and all of it back.
fn table(person: bool, data_here: bool) {
    for (then, now) in NAMES {
        for volume in [true, false] {
            // One without a volume is the same for a script and a person, and beside data that is here.
            if !volume && (person || data_here) {
                continue;
            }
            let case = Case { then, now, volume };
            let at = format!("{case:?}, person {person}, data here {data_here}");
            let Some(w) = World::new(case) else {
                return;
            };
            let before = w.file();
            if data_here {
                starts_empty(&w, case, &at);
            }
            takes_all(&w, case, person, &at);
            w.down();
            // Nothing more is asked, by anybody.
            let again = w.run(NOBODY, &["up", "notes"]);
            assert_eq!(again.code, 0, "{at}: {}", again.stderr);
            w.down();
            gives_all_back(&w, case, (&before, data_here), &at);
            w.down();
        }
    }
}

/// The stack ran here before, without the old data, and has data of its own since.
fn starts_empty(w: &World, case: Case, at: &str) {
    let before = w.file();
    let empty = w.run(NOBODY, &["up", "notes", "--start-empty"]);
    assert_eq!(empty.code, 0, "{at}: {}", empty.stderr);
    assert_eq!((w.file(), w.db_under().as_str()), (before, case.is()));
    std::fs::write(clusters(&w.new).join("notes/since"), "too").unwrap();
    w.down();
}

fn takes_all(w: &World, case: Case, person: bool, at: &str) {
    let before = w.file();
    let up = match person {
        true => {
            w.answer("1");
            w.run(PERSON, &["up", "notes"])
        }
        false => w.run(NOBODY, &["up", "notes", "--take-data"]),
    };
    assert_eq!(up.code, 0, "{at}: {}{}", up.stdout, up.stderr);
    assert!(!up.stderr.contains("[y/N]"), "{at}: {}", up.stderr);
    assert!(w.has_mine(), "{at}: {}", up.stderr);
    let under = if case.volume { case.was() } else { case.is() };
    assert_eq!(w.db_under(), under, "{at}");
    if !case.writes() {
        assert_eq!(w.file(), before, "{at}");
        return;
    }
    let line = format!("stack = \"{}\"", case.was());
    let said = up.stderr.contains(&format!("wrote {line}"));
    assert!(said, "{at}: {}", up.stderr);
    let mut left: Vec<&str> = before.lines().collect();
    left.retain(|l| !l.starts_with("stack") && !w.file().contains(l));
    assert!(left.is_empty(), "{at}: {left:?} is gone");
    assert!(w.file().contains(&line), "{at}: {}", w.file());
}

fn gives_all_back(w: &World, case: Case, (before, data_here): (&str, bool), at: &str) {
    let back = w.run(NOBODY, &["up", "notes", "--give-data-back"]);
    assert_eq!(back.code, 0, "{at}: {}{}", back.stdout, back.stderr);
    assert_eq!(w.file(), before, "{at}");
    assert_eq!(w.db_under(), case.is(), "{at}");
    let there = clusters(&w.old).join("notes/mine").exists();
    assert_eq!((w.has_mine(), there), (false, true), "{at}");
    let since = clusters(&w.new).join("notes/since").exists();
    assert_eq!(since, data_here, "{at}");
}

const RENAMED: Case = Case {
    then: None,
    now: None,
    volume: true,
};

/// The question says what is written, Enter does nothing, and the other answer leaves the file alone.
#[test]
fn the_question_says_what_is_written_and_enter_changes_nothing() {
    let Some(w) = World::new(RENAMED) else {
        return;
    };
    let before = w.file();
    let asked = w.run(NOBODY, &["--json", "-y", "up"]);
    assert_eq!(asked.code, 9, "{}", asked.stdout);
    let v: serde_json::Value = serde_json::from_str(&asked.stdout).unwrap();
    assert_eq!(v["error"]["old_folder"]["writes_stack"], "visits", "{v}");
    assert!(v["error"].get("data_asks").is_none(), "{v}");
    w.answer("");
    let up = w.run(PERSON, &["up", "notes"]);
    assert!(
        up.stderr
            .contains("this writes stack = \"visits\" in doze.hcl"),
        "{}",
        up.stderr
    );
    assert!(up.stdout.contains("nothing was changed"), "{}", up.stdout);
    assert_eq!(w.file(), before);
    assert!(w.old.dir().exists() && !clusters(&w.new).exists());
    w.answer("2");
    let up = w.run(PERSON, &["up", "notes"]);
    assert_eq!(up.code, 0, "{}", up.stderr);
    assert!(!up.stderr.contains("[y/N]"), "{}", up.stderr);
    assert_eq!((w.file(), w.db_under().as_str()), (before, "guests"));
    assert!(clusters(&w.old).join("notes/mine").exists() && !w.has_mine());
}

/// A file that doze cannot change, or not without guessing: nothing moves, and it says what to write by hand. That done, the
/// same command does the rest.
#[test]
fn a_file_that_cannot_be_written_moves_nothing() {
    for read_only in [true, false] {
        let Some(w) = World::new(RENAMED) else {
            return;
        };
        let file = w.here.join("doze.hcl");
        let set =
            |mode| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        let before = match read_only {
            true => w.file(),
            false => format!("stack = \"gue${{\"sts\"}}\"\n{}", w.file()),
        };
        std::fs::write(&file, &before).unwrap();
        if read_only {
            set(0o444);
        }
        let up = w.run(NOBODY, &["up", "notes", "--take-data"]);
        assert_ne!(up.code, 0, "{}", up.stderr);
        let fix = match read_only {
            true => "write stack = \"visits\" in it",
            // It is made of something on purpose.
            false => "make it come out as \"visits\"",
        };
        assert!(up.stderr.contains(fix), "{}", up.stderr);
        assert_eq!(w.file(), before);
        assert!(w.old.dir().exists() && !clusters(&w.new).exists());
        set(0o644);
        std::fs::write(&file, hcl(&w.sb.home(), Some("visits"))).unwrap();
        let up = w.run(NOBODY, &["up", "notes", "--take-data"]);
        assert_eq!(up.code, 0, "{}", up.stderr);
        assert!(w.has_mine() && w.db_under() == "visits");
    }
}

/// The file was changed, and the folders could not be moved after all: then it is as it was.
#[test]
fn a_take_that_is_refused_leaves_the_file_as_it_was() {
    let Some(w) = World::new(RENAMED) else {
        return;
    };
    let before = w.file();
    // Somebody else has the daemon's lock of the old folder.
    let lock = std::fs::File::create(w.old.dir().join("run/doze.daemon.lock")).unwrap();
    lock.lock().unwrap();
    let up = w.run(NOBODY, &["up", "notes", "--take-data"]);
    assert_ne!(up.code, 0, "{}", up.stderr);
    assert_eq!(w.file(), before);
    assert!(w.old.dir().exists() && !w.has_mine());
}

/// What a person wrote in the file since stays: only doze's own line is taken out again.
#[test]
fn the_way_back_leaves_what_was_edited_since() {
    let Some(w) = World::new(RENAMED) else {
        return;
    };
    let up = w.run(NOBODY, &["up", "notes", "--take-data"]);
    assert_eq!(up.code, 0, "{}", up.stderr);
    w.down();
    let file = w.here.join("doze.hcl");
    let edited = format!("{}\n# since\n", w.file());
    std::fs::write(&file, &edited).unwrap();
    let back = w.run(NOBODY, &["up", "notes", "--give-data-back"]);
    assert_eq!(back.code, 0, "{}", back.stderr);
    assert!(
        back.stderr
            .contains("took stack = \"visits\" out of doze.hcl"),
        "{}",
        back.stderr
    );
    assert_eq!(w.file(), format!("{}\n# since\n", hcl(&w.sb.home(), None)));
}
