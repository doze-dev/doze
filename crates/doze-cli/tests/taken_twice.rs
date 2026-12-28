//! Two commands that both decided to take over, or to give back, the same data: one does it, the other changes nothing.
//! And what is said of data that is not there any more.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "support/fixture.rs"]
mod fixture;
// The daemon is a real one, so what asks for a scripted one's socket is not used.
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use doze_projects::{StackKey, legacy, moved};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const PERSON: Terminals = Terminals {
    stdin: true,
    stdout: true,
    stderr: true,
};

/// A project whose folder was renamed, with data under its old name.
struct World {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
    old: StackKey,
    new: StackKey,
    here: PathBuf,
}

fn world() -> World {
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"notes\" {{\n  run = \"sleep 600\"\n}}\n",
        sb.home().display()
    );
    let config = sb.project().join("doze.hcl");
    std::fs::write(&config, hcl).unwrap();
    let old = StackKey::for_config(&sb.home(), &config);
    has(&old, "mine");
    doze_projects::update(old.dir(), |p| {
        p.config = config.to_string_lossy().into_owned();
        p.name = "shop".into();
        moved::note_folder(p, &config);
    })
    .unwrap();
    let here = sb.root.join("renamed");
    std::fs::rename(sb.project(), &here).unwrap();
    let new = StackKey::for_config(&sb.home(), &here.join("doze.hcl"));
    World {
        sb,
        host,
        old,
        new,
        here,
    }
}

fn has(key: &StackKey, file: &str) {
    let data = key.dir().join("clusters/notes");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join(file), "kept").unwrap();
}

fn holds(key: &StackKey, file: &str) -> bool {
    key.dir().join("clusters/notes").join(file).exists()
}

fn doze(program: &Path, here: &Path, args: &[&str]) -> Command {
    let mut doze = Command::new(program);
    doze.args(args)
        .current_dir(here)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    doze
}

fn said(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

impl World {
    fn run(&self, term: Terminals, args: &[&str]) -> fixture::Ran {
        fixture::run_in(&self.sb, &self.host, term, false, &self.here, args)
    }

    /// The data is the project's now, once, and nothing was made in the place it was in.
    fn is_taken(&self, case: &str) {
        assert!(holds(&self.new, "mine"), "{case}: it starts empty");
        assert!(!self.old.dir().exists(), "{case}: a lock made it anew");
        let aside = legacy::set_aside(&self.sb.home());
        let lost = aside.iter().any(|a| a.dir.join("clusters").exists());
        assert!(!lost, "{case}: {aside:?}");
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

/// It is asked in one window, and done in another before the answer comes. Whether that one's stack still runs or not.
#[test]
fn an_answer_that_comes_after_another_took_the_data_changes_nothing() {
    if !setup::sockets() {
        return;
    }
    for stops in [false, true] {
        let mut w = world();
        let (program, here) = (w.sb.program(), w.here.clone());
        w.host.answers.borrow_mut().push_back("1".into());
        w.host.at_question = Some(Box::new(move || {
            let took = doze(&program, &here, &["up", "--take-data"])
                .output()
                .unwrap();
            assert!(took.status.success(), "{}", said(&took));
            if stops {
                let down = doze(&program, &here, &["down"]).output().unwrap();
                assert!(down.status.success(), "{}", said(&down));
            }
        }));
        let late = w.run(PERSON, &["up"]);
        w.is_taken(&late.stderr);
        assert_ne!(late.code, 0, "{}", late.stderr);
        assert!(!late.stderr.contains("took over what"), "{}", late.stderr);
        assert!(late.stderr.contains("nothing was moved"), "{}", late.stderr);
        // What it names as the way out is one.
        let again = w.run(Terminals::default(), &["up"]);
        assert_eq!(again.code, 0, "{}", again.stderr);
        assert!(moved::taken(w.new.dir()).is_some());
    }
}

#[test]
fn of_two_at_once_one_takes_the_data() {
    if !setup::sockets() {
        return;
    }
    for _ in 0..5 {
        let w = world();
        // It has something itself, which is set aside once.
        has(&w.new, "own");
        let go = || {
            doze(&w.sb.program(), &w.here, &["up", "--take-data"])
                .spawn()
                .unwrap()
        };
        let both = [go(), go()].map(|c| c.wait_with_output().unwrap());
        let words = both.each_ref().map(said);
        assert!(holds(&w.new, "mine"), "it starts empty: {words:?}");
        assert!(!w.old.dir().exists(), "{words:?}");
        let took = words.iter().filter(|s| s.contains("took over what"));
        assert_eq!(took.count(), 1, "{words:?}");
        let kept = legacy::set_aside(&w.sb.home());
        let kept = kept.iter().map(|a| StackKey::new(&a.dir));
        let kept = kept.filter(|k| k.dir().join("clusters").exists());
        let kept: Vec<_> = kept.collect();
        assert!(kept.len() == 1 && kept.iter().all(|k| holds(k, "own")));
    }
}

#[test]
fn of_two_at_once_one_gives_the_data_back() {
    if !setup::sockets() {
        return;
    }
    for _ in 0..5 {
        let w = world();
        has(&w.new, "own");
        let take = w.run(Terminals::default(), &["up", "--take-data"]);
        assert_eq!(take.code, 0, "{}", take.stderr);
        assert_eq!(w.run(Terminals::default(), &["down"]).code, 0);
        let go = || {
            doze(&w.sb.program(), &w.here, &["up", "--give-data-back"])
                .spawn()
                .unwrap()
        };
        let both = [go(), go()].map(|c| c.wait_with_output().unwrap());
        let words = both.each_ref().map(said);
        assert!(holds(&w.old, "mine") && holds(&w.new, "own"), "{words:?}");
        let gave = words.iter().filter(|s| s.contains("put the data back"));
        assert_eq!(gave.count(), 1, "{words:?}");
    }
}

/// The folder that was set aside is deleted by hand: what is said of the stack's start is so.
#[test]
fn data_set_aside_that_is_gone_is_not_said_to_be_back() {
    if !setup::sockets() {
        return;
    }
    let w = world();
    has(&w.new, "own");
    let none = Terminals::default();
    let take = w.run(none, &["up", "--take-data"]);
    assert_eq!(take.code, 0, "{}", take.stderr);
    assert_eq!(w.run(none, &["down"]).code, 0);
    let aside = moved::taken(w.new.dir()).unwrap().aside.unwrap();
    std::fs::remove_dir_all(&aside).unwrap();
    let back = w.run(none, &["up", "--give-data-back"]);
    assert_eq!(back.code, 0, "{}", back.stderr);
    assert!(holds(&w.old, "mine") && !holds(&w.new, "own"));
    let said = back.stderr.replace(['\n', ' '], "");
    assert!(said.contains("whatwasherebeforeisnotin"), "{}", back.stderr);
}
