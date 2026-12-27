//! Names and files that would steer a shell, a terminal or doze itself: what `uninstall` prints can be pasted and read, it
//! writes nothing outside doze's folder, and it waits for nothing that never comes.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/uninstall_world.rs"]
mod world;

use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;
use world::{NONE, Part, World, link, write};

/// A command that is printed is one that a shell reads as it was meant, and a name with control characters says them.
#[test]
fn what_is_printed_can_be_pasted_and_does_not_steer_the_terminal() {
    let w = World::new("odd", &[Part::Files]);
    let (plain, odd) = (w.at("other"), w.at("$(touch ran); 'x'"));
    for home in [&plain, &odd] {
        std::fs::create_dir_all(home).unwrap();
    }
    let homes = format!("{}\n{}\n", plain.display(), odd.display());
    write(&w.sb.home().join("homes"), &homes);
    write(&w.sb.home().join("letter\n\u{1b}[2J.txt"), "mine");
    for args in [
        &["uninstall", "--dry-run", "--delete-data"][..],
        &["--yes", "uninstall"],
    ] {
        let ran = w.doze(NONE, args);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(!format!("{}{}", ran.stdout, ran.stderr).contains('\u{1b}'));
        assert!(
            ran.stdout.contains(r"letter\n\u{1b}[2J.txt"),
            "{}",
            ran.stdout
        );
        let commands: Vec<&str> = ran
            .stdout
            .lines()
            .filter_map(|l| {
                l.trim()
                    .strip_prefix("DOZE_HOME=")?
                    .split_once(" doze uninstall")
            })
            .map(|(home, _)| home)
            .collect();
        assert_eq!(commands.len(), 2, "{}", ran.stdout);
        for (word, home) in commands.iter().zip([&plain, &odd]) {
            let out = Command::new("/bin/sh")
                .current_dir(w.at("tmp"))
                .args(["-c", &format!("printf %s {word}")])
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                home.display().to_string()
            );
        }
        assert!(!w.at("tmp/ran").exists());
    }
}

/// A folder of doze's that is a link: the link goes, the list says where it leads, and nothing is made there.
#[test]
fn a_folder_of_dozes_that_is_a_link_is_said_and_nothing_is_made_where_it_leads() {
    let w = World::new("linked", &[Part::Files]);
    for name in ["cache", "desk", "reports", "resets"] {
        write(&w.at("mine").join(name).join("own"), "mine");
        link(&w.sb.home().join(name), &w.at("mine").join(name));
    }
    let dry = w.doze(NONE, &["uninstall", "--dry-run"]);
    let ran = w.doze(NONE, &["--yes", "uninstall"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    for name in ["cache", "desk", "reports", "resets"] {
        let to = w.at("mine").join(name);
        assert!(
            dry.stdout
                .contains(&format!("{name} (a link; {} stays)", to.display())),
            "{}",
            dry.stdout
        );
        let all: Vec<_> = std::fs::read_dir(&to)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(all, ["own"], "{name}");
        assert!(!world::is_there(&w.sb.home().join(name)), "{name}");
    }
}

/// A pipe where a lock is: nothing ever writes to it, and it is not waited for.
#[test]
fn a_pipe_at_a_locks_place_is_not_waited_for() {
    for at in [
        "locks/backup.lock",
        "locks/uninstall.lock",
        "desk/app.lock",
        "projects/shop-1/run/doze.daemon.lock",
        "backups/shop/restoring.lock",
        "backups/shop/2026-01-01-000000.tar.part",
    ] {
        let w = World::new("pipe", &[Part::Files, Part::Data]);
        let pipe = w.sb.home().join(at);
        std::fs::create_dir_all(pipe.parent().unwrap()).unwrap();
        assert!(
            Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );
        // Lets go of a doze that waits, so that the test ends.
        let (done, over) = mpsc::channel::<()>();
        let waited = std::thread::spawn(move || {
            let waits = over.recv_timeout(Duration::from_secs(20)).is_err();
            while waits && over.recv_timeout(Duration::from_millis(50)).is_err() {
                let _ = std::fs::File::options().read(true).write(true).open(&pipe);
            }
            waits
        });
        let ran = w.doze(NONE, &["--yes", "uninstall", "--delete-data"]);
        done.send(()).unwrap();
        assert!(
            !waited.join().unwrap(),
            "{at}: {}{}",
            ran.stdout,
            ran.stderr
        );
    }
}
