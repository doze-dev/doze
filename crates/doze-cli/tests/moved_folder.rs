//! A project whose folder was moved or renamed, with the real daemon: `doze up` finds the data it had, asks which to start
//! with, and never starts empty beside it unasked.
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
use doze_projects::half_way::{Disk, Line, Of, Plan, RealDisk};
use doze_projects::moved::Wrote;
use std::path::{Path, PathBuf};

const PERSON: Terminals = Terminals {
    stdin: true,
    stdout: true,
    stderr: true,
};

/// A project that ran once in one folder, with something in `$DATA`, then went to another.
struct Moved {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
    old: StackKey,
    here: PathBuf,
    new: StackKey,
}

/// `named`: doze.hcl gives the stack a name; without, it is called after its folder.
fn moved(named: bool, go: fn(&Path, &Path)) -> Option<Moved> {
    if !Path::new("/bin/sh").exists() || !setup::sockets() {
        return None;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let hcl = format!(
        "{}home = \"{}\"\n\napp \"notes\" {{\n  run = \"touch $DATA/up; while :; do sleep 0.1; done\"\n}}\n",
        if named { "stack = \"shop\"\n" } else { "" },
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let old = StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let here = sb.root.join("renamed");
    let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    let down = fixture::run(&sb, &host, Terminals::default(), false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    std::fs::write(data(&old).join("mine"), "kept").unwrap();
    std::fs::write(data(&old).join("kept-volumes.json"), "[]").unwrap();
    go(&sb.project(), &here);
    let new = StackKey::for_config(&sb.home(), &here.join("doze.hcl"));
    assert_ne!(old.dir(), new.dir());
    Some(Moved {
        sb,
        host,
        old,
        here,
        new,
    })
}

fn renamed(from: &Path, to: &Path) {
    std::fs::rename(from, to).unwrap();
}

fn data(key: &StackKey) -> PathBuf {
    key.dir().join("clusters/notes")
}

impl Moved {
    fn run(&self, term: Terminals, args: &[&str]) -> fixture::Ran {
        fixture::run_in(&self.sb, &self.host, term, false, &self.here, args)
    }

    /// The doze.hcl that the project had where its data was first.
    fn old_config(&self) -> String {
        self.sb
            .project()
            .join("doze.hcl")
            .to_string_lossy()
            .into_owned()
    }

    fn answers(&self, with: &str) {
        self.host.answers.borrow_mut().push_back(with.to_owned());
    }
}

impl Drop for Moved {
    fn drop(&mut self) {
        for key in [&self.old, &self.new] {
            if let Some(p) = doze_projects::daemon_pid(key).filter(|p| p.alive) {
                let _ = doze_os::process::terminate(p.pid);
            }
        }
    }
}

/// The stack's name went with the folder's, as it does without a `stack` in doze.hcl. Nobody is there to ask.
#[test]
fn nothing_starts_empty_beside_the_old_data_unasked() {
    for named in [true, false] {
        let Some(m) = moved(named, renamed) else {
            return;
        };
        for args in [&["--json", "-y", "up"][..], &["up"], &["run", "--", "true"]] {
            let ran = m.run(Terminals::default(), args);
            assert_eq!(ran.code, 9, "{args:?}: {}\n{}", ran.stdout, ran.stderr);
            assert!(!data(&m.new).exists(), "{args:?} started it empty");
        }
        let ran = m.run(Terminals::default(), &["up"]);
        for flag in ["--take-data", "--start-empty"] {
            assert!(ran.stderr.contains(flag), "{}", ran.stderr);
        }
        let ran = m.run(Terminals::default(), &["--json", "-y", "up"]);
        let v: serde_json::Value = serde_json::from_str(&ran.stdout).unwrap();
        let old = &v["error"]["old_folder"];
        assert_eq!(old["state"], m.old.dir().to_str().unwrap(), "{v}");
        assert_eq!(old["blocks"], serde_json::json!(["notes"]));
        assert_eq!(old["sure"], true);
    }
}

#[test]
fn the_first_choice_takes_the_data_over() {
    let Some(m) = moved(false, renamed) else {
        return;
    };
    // Enter alone does nothing, sure as it is whose data it is.
    m.answers("");
    let up = m.run(PERSON, &["up"]);
    assert!(up.stdout.contains("nothing was changed"), "{}", up.stdout);
    assert!(m.old.dir().exists() && !data(&m.new).exists());
    m.answers("1");
    let up = m.run(PERSON, &["up"]);
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    for file in ["mine", "kept-volumes.json"] {
        assert!(data(&m.new).join(file).exists(), "{file}: {}", up.stderr);
    }
    assert!(!m.old.dir().exists());
    let again = m.run(Terminals::default(), &["up"]);
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert!(!again.stderr.contains("take-data"), "{}", again.stderr);
}

/// A person may start empty: the old data stays, is told of as long as it is there, and can be had later. What was here by
/// then is set aside.
#[test]
fn started_empty_the_old_data_is_told_of_until_it_is_taken() {
    let Some(m) = moved(true, renamed) else {
        return;
    };
    m.answers("no idea");
    let up = m.run(PERSON, &["up"]);
    assert!(up.stdout.contains("nothing was changed"), "{}", up.stdout);
    assert!(!data(&m.new).exists());
    m.answers("2");
    let up = m.run(PERSON, &["up"]);
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    assert!(!data(&m.new).join("mine").exists());
    let again = m.run(Terminals::default(), &["up"]);
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert!(again.stderr.contains("--take-data"), "{}", again.stderr);
    std::fs::write(data(&m.new).join("since"), "too").unwrap();
    // A container of the stack was made again here: the note of the old folder speaks of the one before.
    for (of, id) in [(&m.old, "before"), (&m.new, "now")] {
        let last = format!("{{\"id\": \"{id}\", \"container\": \"shop-notes\"}}");
        std::fs::write(data(of).join("last-container.json"), last).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let runs = m.run(Terminals::default(), &["up", "--take-data"]);
    assert_ne!(runs.code, 0, "{}", runs.stdout);
    assert!(runs.stderr.contains("doze down"), "{}", runs.stderr);
    assert_eq!(m.run(Terminals::default(), &["down"]).code, 0);
    let take = m.run(Terminals::default(), &["up", "--take-data"]);
    assert_eq!(take.code, 0, "{}", take.stderr);
    assert!(data(&m.new).join("mine").exists());
    let last = std::fs::read_to_string(data(&m.new).join("last-container.json")).unwrap();
    assert!(last.contains("now"), "{last}");
    let aside = doze_projects::legacy::set_aside(&m.sb.home());
    assert_eq!(aside.len(), 1, "{aside:?}");
    assert!(aside[0].dir.join("clusters/notes/since").exists());
}

/// The folder was renamed under a stack that runs: its daemon is stopped before its data goes anywhere.
#[test]
fn what_still_runs_from_the_old_folder_is_stopped_first() {
    let Some(m) = moved(true, |from, to| {
        let _ = (from, to);
    }) else {
        return;
    };
    let up = fixture::run(&m.sb, &m.host, Terminals::default(), false, &["up"]);
    assert_eq!(up.code, 0, "{}", up.stderr);
    let pid = doze_projects::daemon_pid(&m.old).unwrap().pid;
    renamed(&m.sb.project(), &m.here);
    let take = m.run(Terminals::default(), &["up", "--take-data"]);
    assert_eq!(take.code, 0, "{}", take.stderr);
    assert!(!doze_os::process::alive(pid));
    let new = StackKey::for_config(&m.sb.home(), &m.here.join("doze.hcl"));
    assert!(data(&new).join("mine").exists());
    assert_eq!(m.run(Terminals::default(), &["down"]).code, 0);
}

/// It never saw `doze up`: what `doze run` started kept data all the same, and its folder is known by its number.
#[test]
fn one_that_only_ran_a_command_is_found_after_a_move_too() {
    if !Path::new("/bin/sh").exists() || !setup::sockets() {
        return;
    }
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let hcl = format!(
        "home = \"{}\"\n\napp \"notes\" {{\n  run = \"sleep 600\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let old = StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let none = Terminals::default();
    let ran = fixture::run(&sb, &host, none, false, &["run", "--", "true"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    // Now, as `down` writes it too, and one that is killed never sees a `down`.
    let record = doze_projects::load(old.dir()).unwrap().unwrap();
    assert!(record.extra.contains_key("folder_id"), "{record:?}");
    let down = fixture::run(&sb, &host, none, false, &["down"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    std::fs::create_dir_all(data(&old)).unwrap();
    std::fs::write(data(&old).join("mine"), "kept").unwrap();
    let here = sb.root.join("renamed");
    renamed(&sb.project(), &here);
    let up = fixture::run_in(&sb, &host, none, false, &here, &["up"]);
    assert_eq!(up.code, 9, "{}\n{}", up.stdout, up.stderr);
}

/// The old folder is there still: this one is a copy, with data of its own. Said at its first start, and no more.
#[test]
fn a_copy_starts_with_its_own_and_says_so_once() {
    let Some(m) = moved(true, |from, to| {
        std::fs::create_dir(to).unwrap();
        std::fs::copy(from.join("doze.hcl"), to.join("doze.hcl")).unwrap();
    }) else {
        return;
    };
    let up = m.run(Terminals::default(), &["up"]);
    assert_eq!(up.code, 0, "{}", up.stderr);
    assert!(up.stderr.contains("data of its own"), "{}", up.stderr);
    assert!(data(&m.old).join("mine").exists());
    let again = m.run(Terminals::default(), &["up"]);
    assert!(
        !again.stderr.contains("data of its own"),
        "{}",
        again.stderr
    );
}

/// A script checks the project out into a new folder each time, and deletes it after: only the name says that it may be the
/// same one. It starts, and says at every `up` where the old data is.
#[test]
fn a_guess_by_name_stops_no_script() {
    let fresh = |from: &Path, to: &Path| {
        let hcl = std::fs::read(from.join("doze.hcl")).unwrap();
        std::fs::remove_dir_all(from).unwrap();
        std::fs::create_dir(to).unwrap();
        std::fs::write(to.join("doze.hcl"), hcl).unwrap();
    };
    for first in [&["--json", "-y", "up"][..], &["up"], &["run", "--", "true"]] {
        let Some(m) = moved(true, fresh) else {
            return;
        };
        let old = doze_os::fs::shown(m.old.dir()).to_string();
        let ran = m.run(Terminals::default(), first);
        assert_eq!(ran.code, 0, "{first:?}: {}\n{}", ran.stdout, ran.stderr);
        assert!(!data(&m.new).join("mine").exists());
        let said = format!("{}{}", ran.stdout, ran.stderr);
        assert!(said.contains(&old), "{first:?}: {said}");
        let again = m.run(Terminals::default(), &["--json", "-y", "up"]);
        assert_eq!(again.code, 0, "{}", again.stderr);
        let v: serde_json::Value = serde_json::from_str(&again.stdout).unwrap();
        let line = v["data_warnings"][0].as_str().unwrap_or_default();
        assert!(line.contains(&old) && line.contains("--take-data"), "{v}");
    }
    // Who can be asked is.
    let Some(m) = moved(true, fresh) else {
        return;
    };
    // Enter alone takes no data that may be another project's, and starts nothing.
    m.answers("");
    let up = m.run(PERSON, &["up"]);
    assert!(up.stdout.contains("nothing was changed"), "{}", up.stdout);
    assert!(m.old.dir().exists() && !data(&m.new).exists());
    m.answers("1");
    let up = m.run(PERSON, &["up"]);
    assert_eq!(up.code, 0, "{}\n{}", up.stdout, up.stderr);
    assert!(data(&m.new).join("mine").exists(), "{}", up.stderr);
    // It was another's after all.
    assert!(up.stderr.contains("--give-data-back"), "{}", up.stderr);
    let runs = m.run(PERSON, &["up", "--give-data-back"]);
    assert!(runs.stderr.contains("doze down"), "{}", runs.stderr);
    assert_eq!(m.run(PERSON, &["down"]).code, 0);
    let was = m.old_config();
    let back = m.run(PERSON, &["up", "--give-data-back"]);
    assert_eq!(back.code, 0, "{}\n{}", back.stdout, back.stderr);
    assert!(data(&m.old).join("mine").exists() && !data(&m.new).join("mine").exists());
    let record = doze_projects::load(m.old.dir()).unwrap().unwrap();
    assert_eq!((record.config, record.name.as_str()), (was, "shop"));
    assert!(doze_projects::moved::taken(m.old.dir()).is_none());
}

/// A record of a project on a disk that is not connected: its data is as likely that project's still.
#[test]
fn the_data_of_a_project_whose_disk_is_away_is_not_offered() {
    let Some(m) = moved(true, |from, to| std::fs::rename(from, to).unwrap()) else {
        return;
    };
    let disks = ["/Volumes", "/mnt"];
    let disks = disks.into_iter().find(|d| Path::new(d).is_dir()).unwrap();
    doze_projects::update(m.old.dir(), |p| {
        p.config = format!("{disks}/dzd-no-such-disk/shop/doze.hcl");
        p.extra.clear();
    })
    .unwrap();
    for said in ["", "1"] {
        m.answers(said);
        let up = m.run(PERSON, &["up"]);
        assert!(
            up.stderr.contains("Start without it? [y/N]"),
            "{}",
            up.stderr
        );
        assert!(!up.stderr.contains("[1]"), "{}", up.stderr);
        assert!(up.stdout.contains("nothing was changed"), "{}", up.stdout);
    }
    assert!(m.old.dir().exists() && !data(&m.new).exists());
    m.answers("y");
    let up = m.run(PERSON, &["up"]);
    assert_eq!(up.code, 0, "{}", up.stderr);
    assert!(!data(&m.new).join("mine").exists() && data(&m.old).join("mine").exists());
}

/// Nothing is written in doze.hcl here.
const REAL: RealDisk = RealDisk(|_, _, _| Ok(()));

/// Killed after its first move.
struct Killed(std::cell::Cell<bool>);

impl Disk for Killed {
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        match self.0.replace(true) {
            true => Err(std::io::Error::other("killed")),
            false => REAL.rename(from, to),
        }
    }
    fn write(&self, file: &Path, text: &[u8]) -> std::io::Result<()> {
        REAL.write(file, text)
    }
    fn line(&self, file: &Path, wrote: &Wrote, line: Line) -> Result<(), String> {
        REAL.line(file, wrote, line)
    }
    fn remove(&self, _: &Path) -> std::io::Result<()> {
        Err(std::io::Error::other("killed"))
    }
    fn record(
        &self,
        _: &Path,
        _: &dyn Fn(&mut doze_projects::Project),
    ) -> Result<(), doze_projects::Error> {
        Err(doze_projects::Error::Io(std::io::Error::other("killed")))
    }
}

/// Every command says where the data is and starts nothing, and the same one goes on.
#[test]
fn a_take_or_a_give_back_that_was_cut_short_goes_on_when_it_is_said_again() {
    let Some(m) = moved(true, renamed) else {
        return;
    };
    let none = Terminals::default();
    let empty = m.run(none, &["up", "--start-empty"]);
    assert_eq!(empty.code, 0, "{}", empty.stderr);
    std::fs::write(data(&m.new).join("since"), "too").unwrap();
    assert_eq!(m.run(none, &["down"]).code, 0);
    let config = m.here.join("doze.hcl");
    let here = Of {
        dir: m.new.dir(),
        config: &config,
        stack: "shop",
    };
    for flag in ["--take-data", "--give-data-back"] {
        let plan = match flag {
            "--take-data" => Plan::take(&doze_projects::load(m.old.dir()).unwrap().unwrap(), here),
            _ => Plan::give_back(doze_projects::moved::taken(m.new.dir()).unwrap(), here),
        };
        let stopped = plan
            .run(&Killed(false.into()), &[], Default::default())
            .unwrap_err();
        assert!(stopped.moved, "{stopped:?}");
        let other = match flag {
            "--take-data" => "--give-data-back",
            _ => "--take-data",
        };
        for args in [
            &["up"][..],
            &["run", "--", "true"],
            &["up", other],
            &["--json", "-y", "up"],
        ] {
            let ran = m.run(none, args);
            assert_ne!(ran.code, 0, "{flag}, {args:?}: {}", ran.stderr);
            let said = format!("{}{}", ran.stdout, ran.stderr);
            assert!(
                said.contains(&format!("doze up {flag}")),
                "{args:?}: {said}"
            );
            assert!(!data(&m.new).exists(), "{args:?}: it started empty");
        }
        if flag == "--take-data" {
            let doctor = m.run(none, &["doctor", "--look"]);
            assert!(
                doctor.stdout.contains("do not delete it"),
                "{}",
                doctor.stdout
            );
            assert!(
                !doctor.stdout.contains("safe to delete"),
                "{}",
                doctor.stdout
            );
        }
        let on = m.run(none, &["up", flag]);
        assert_eq!(on.code, 0, "{flag}: {}\n{}", on.stdout, on.stderr);
        let takes = flag == "--take-data";
        assert_eq!(data(&m.new).join("mine").exists(), takes, "{flag}");
        assert_eq!(data(&m.new).join("since").exists(), !takes, "{flag}");
        assert_eq!(m.old.dir().exists(), !takes, "{flag}");
        assert_eq!(m.run(none, &["down"]).code, 0);
    }
}

/// What a daemon that nobody's command looked before says, and it starts nothing.
fn daemon_refuses(m: &Moved) -> String {
    let mut daemon = std::process::Command::new(m.sb.program())
        .args(["__daemon", "--config"])
        .arg(m.here.join("doze.hcl"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // One that starts after all would serve without end.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while daemon.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > until {
            daemon.kill().unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let out = daemon.wait_with_output().unwrap();
    assert!(!out.status.success());
    assert!(doze_projects::daemon_pid(&m.new).is_none_or(|p| !p.alive));
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// The daemon looks itself: whoever starts it, an app or a login item. And of a plan that can never be finished it is
/// said that nothing was moved, and what to delete; that done, the stack starts.
#[test]
fn a_daemon_does_not_start_half_way_and_a_hopeless_plan_says_the_way_out() {
    let Some(m) = moved(true, renamed) else {
        return;
    };
    let config = m.here.join("doze.hcl");
    let here = Of {
        dir: m.new.dir(),
        config: &config,
        stack: "shop",
    };
    let plan = Plan::take(&doze_projects::load(m.old.dir()).unwrap().unwrap(), here);
    // Written down, and killed before the first move.
    let stopped = plan
        .run(&Killed(true.into()), &[], Default::default())
        .unwrap_err();
    assert!(!stopped.moved, "{stopped:?}");
    let said = daemon_refuses(&m);
    assert!(
        said.contains("doze up --take-data, which goes on"),
        "{said}"
    );
    std::fs::remove_dir_all(m.old.dir()).unwrap();
    let file = m.new.dir().with_extension("moving");
    let name = file.file_name().unwrap().to_str().unwrap();
    let none = Terminals::default();
    let up = m.run(none, &["up"]);
    let again = m.run(none, &["up", "--take-data"]);
    assert!(up.code != 0 && again.code != 0, "{}", again.stderr);
    for said in [up.stderr, again.stderr, daemon_refuses(&m)] {
        let told = said.contains("nothing was moved") && said.contains(name);
        assert!(told && !said.contains("goes on"), "{said}");
    }
    std::fs::remove_file(&file).unwrap();
    let up = m.run(none, &["up"]);
    assert_eq!(up.code, 0, "{}", up.stderr);
    assert_eq!(m.run(none, &["down"]).code, 0);
}

/// There is one way back only.
#[test]
fn a_second_take_from_another_folder_says_that_the_first_is_given_back_first() {
    let Some(m) = moved(true, renamed) else {
        return;
    };
    let none = Terminals::default();
    let take = m.run(none, &["up", "--take-data"]);
    assert_eq!(take.code, 0, "{}", take.stderr);
    assert_eq!(m.run(none, &["down"]).code, 0);
    let again = m.run(none, &["up", "--take-data"]);
    assert_eq!(again.code, 0, "nothing more is there: {}", again.stderr);
    assert_eq!(m.run(none, &["down"]).code, 0);
    let third = StackKey::new(m.old.dir().with_file_name("shop-third"));
    std::fs::create_dir_all(data(&third)).unwrap();
    std::fs::write(data(&third).join("mine"), "third").unwrap();
    doze_projects::update(third.dir(), |p| {
        p.config =
            m.sb.root
                .join("gone/doze.hcl")
                .to_string_lossy()
                .into_owned();
        p.name = "shop".into();
    })
    .unwrap();
    let more = m.run(none, &["up", "--take-data"]);
    assert_ne!(more.code, 0, "{}", more.stderr);
    assert!(more.stderr.contains("--give-data-back"), "{}", more.stderr);
    assert!(third.dir().exists() && data(&m.new).join("mine").exists());
}
