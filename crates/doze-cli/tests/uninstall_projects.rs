//! The projects' folders in a doze home, and folders of projects elsewhere in it, in a sandbox: what goes with
//! `--delete-data`, what is not doze's there, and a run that stopped halfway through one.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/uninstall_world.rs"]
mod world;

use std::os::unix::fs::PermissionsExt as _;
use world::{NONE, Part, World, write};

const DELETE: [&str; 3] = ["--yes", "uninstall", "--delete-data"];

/// A `DOZE_HOME` is shown to be doze's by its projects. One that a run could not finish, or was killed in, still is.
#[test]
fn a_run_that_stopped_halfway_through_a_project_is_finished_by_the_next() {
    let mut w = World::new("halfway", &[Part::Data]);
    w.of_a_doze_home();
    let closed = "clusters/db/closed";
    write(&w.at("home/projects/shop-1").join(closed).join("f"), "x");
    let mode = |at: &str, m| {
        let at = w.at("home/projects").join(at).join(closed);
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(m)).unwrap();
    };
    mode("shop-1", 0o500);
    let ran = w.doze(NONE, &DELETE);
    assert_eq!(ran.code, 10, "{}{}", ran.stdout, ran.stderr);
    mode(".going-shop-1", 0o700);
    let ran = w.doze(NONE, &DELETE);
    assert_eq!(ran.code, 0, "{}{}", ran.stdout, ran.stderr);
    assert!(!w.sb.home().exists(), "{}", ran.stdout);

    // Killed once the record was gone.
    let mut w = World::new("killed", &[]);
    w.of_a_doze_home();
    write(
        &w.at("home/projects/.going-shop-1/run/doze.daemon.lock"),
        "uninstall\n",
    );
    write(&w.at("home/projects/.going-shop-1/clusters/db/base"), "x");
    let ran = w.doze(NONE, &DELETE);
    assert_eq!(ran.code, 0, "{}{}", ran.stdout, ran.stderr);
    assert!(!w.sb.home().exists(), "{}", ran.stdout);
}

/// A person's file right in a project's folder, or in its `run`, is named. In their own home it goes with the data they asked
/// to delete; in a `DOZE_HOME` it stays.
#[test]
fn a_file_of_the_persons_in_a_projects_folder_is_named() {
    for own in [true, false] {
        let mut w = World::new("notes", &[Part::Files, Part::Data]);
        if !own {
            w.of_a_doze_home();
        }
        let theirs = ["my-notes.txt", "run/letter"].map(|f| w.at("home/projects/shop-1").join(f));
        for at in &theirs {
            write(at, "mine");
        }
        write(&w.at("home/projects/shop-1/run/doze.pid"), "1\n");
        let dry = w.doze(NONE, &["uninstall", "--dry-run", "--delete-data"]);
        let ran = w.doze(NONE, &DELETE);
        assert_eq!(ran.code, 0, "{own}: {}{}", ran.stdout, ran.stderr);
        for at in &theirs {
            let (goes, stays) = dry
                .stdout
                .split_once("This stays")
                .unwrap_or((&dry.stdout, ""));
            let named = if own { goes } else { stays };
            assert!(
                named.contains(&at.display().to_string()),
                "{own}: {}",
                dry.stdout
            );
            assert_eq!(at.is_file(), !own, "{own}: {}", ran.stdout);
        }
        assert!(!w.has(Part::Data), "{own}: {}", ran.stdout);
        assert!(!w.at("home/projects/shop-1/project.json").exists());
        assert!(!w.at("home/projects/shop-1/run/doze.pid").exists());
    }
}

/// A project's own folder in doze's: its source, wherever it is, and the data its doze.hcl keeps in a place of its own. It is no
/// file that doze does not know: it stays whole, and is said once.
#[test]
fn a_projects_own_folder_in_dozes_stays() {
    for own in [true, false] {
        let mut w = World::new("own", &[Part::Files, Part::Data]);
        if !own {
            w.of_a_doze_home();
        }
        let theirs = [
            ("blog", "blog/doze.hcl"),
            ("code", "code/deep/shop/doze.hcl"),
            ("projects/source-1", "projects/source-1/doze.hcl"),
            ("data", "data/shop/project.json"),
            // Doze reads any file that ends so.
            ("site", "site/site.doze.hcl"),
            ("parts", "parts/db.hcl"),
            ("projects/parts-1", "projects/parts-1/db.hcl"),
        ];
        write(&w.at("home/projects/parts-1/project.json"), world::RECORD);
        write(&w.at("home/projects/source-1/project.json"), world::RECORD);
        for (_, file) in theirs {
            write(&w.sb.home().join(file), world::RECORD);
            write(&w.sb.home().join(file).with_file_name("main.rs"), "mine");
        }
        let dry = w.doze(NONE, &["uninstall", "--dry-run", "--delete-data"]);
        let ran = w.doze(NONE, &DELETE);
        assert_eq!(ran.code, 0, "{own}: {}{}", ran.stdout, ran.stderr);
        for (whole, file) in theirs {
            let at = w.sb.home().join(file);
            assert!(at.is_file(), "{own} {file}: {}", ran.stdout);
            assert!(at.with_file_name("main.rs").is_file(), "{own} {file}");
            let line = format!("{} (", w.sb.home().join(whole).display());
            assert_eq!(
                dry.stdout.matches(&line).count(),
                1,
                "{line}: {}",
                dry.stdout
            );
            let stays = dry.stdout.split_once("This stays").unwrap().1;
            assert!(stays.contains(&line), "{line}: {}", dry.stdout);
        }
        assert!(
            !w.has(Part::Data) && !w.has(Part::Files),
            "{own}: {}",
            ran.stdout
        );
    }
}

/// The home is a project's source itself: its file and all that is beside it stay, and so does what is in a folder of doze's
/// beside such a file. What doze made there goes, and so does the data that doze keeps.
#[test]
fn a_project_right_in_dozes_folder_stays() {
    for (hcl, beside) in [
        ("doze.hcl", &["compose.yaml", ".env", "web/index.html"][..]),
        ("db.hcl", &["seed.sql"]),
        ("projects/doze.hcl", &["projects/seed.sql"]),
    ] {
        let w = World::new("inhome", &[Part::Files, Part::Data]);
        let theirs: Vec<_> = [&hcl]
            .into_iter()
            .chain(beside)
            .map(|f| w.sb.home().join(f))
            .collect();
        for at in &theirs {
            write(at, "mine");
        }
        write(&w.at("home/letters/one"), "x");
        let ran = w.doze(NONE, &DELETE);
        assert_eq!(ran.code, 0, "{hcl}: {}{}", ran.stdout, ran.stderr);
        for at in &theirs {
            assert_eq!(
                std::fs::read_to_string(at).unwrap(),
                "mine",
                "{}",
                ran.stdout
            );
        }
        assert!(
            ran.stdout.contains("a project's own file"),
            "{hcl}: {}",
            ran.stdout
        );
        assert!(
            !w.has(Part::Data) && !w.has(Part::Files),
            "{hcl}: {}",
            ran.stdout
        );
        // Beside the home's file is all of the home.
        let of_home = !hcl.starts_with("projects");
        assert_eq!(w.at("home/letters").exists(), of_home, "{hcl}");
        assert_eq!(w.at("home/projects").exists(), !of_home, "{hcl}");
    }
}
