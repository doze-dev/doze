//! Whose the stack name `shared` is: doze's own daemon's, and no project's, whichever way the name comes about and whether
//! or not the stack takes `.doze` names.

use super::Zone;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A doze home, and projects beside it.
struct World(PathBuf);

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The sentence; `folder`: the name is the project folder's.
fn refused(folder: bool) -> String {
    let whose = if folder {
        ", as this one is after its folder"
    } else {
        ""
    };
    format!(
        "a stack cannot be called \"shared\"{whose}: the containers that projects share have their addresses under that \
         name (<name>.shared.doze). Set another stack = \"…\" in this project's doze.hcl"
    )
}

impl World {
    fn new(tag: &str) -> World {
        let dir = std::env::temp_dir().join(format!("dz-names-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let w = World(dir);
        for dir in ["home", "work/shop", "work/shared"] {
            std::fs::create_dir_all(w.0.join(dir)).unwrap();
        }
        w
    }

    /// The zone of the stack a daemon started with `<dir>/doze.hcl` runs, its text `hcl`, when there is one.
    fn zone(&self, dir: &str, hcl: Option<&str>) -> Result<Zone, String> {
        let file = self.0.join(dir).join("doze.hcl");
        if let Some(hcl) = hcl {
            std::fs::write(&file, hcl).unwrap();
        }
        let env = BTreeMap::from([
            (
                "DOZE_HOME".to_owned(),
                self.0.join("home").display().to_string(),
            ),
            ("DOZE_ZONE".to_owned(), "on".to_owned()),
        ]);
        let file = file.display().to_string();
        let joins = crate::share::Joins::new(&env, "no-such-doze".into(), "0.0.0")?;
        let cfg = crate::entry::load(&file, "0.0.0", &doze_config::NoModules, env, &joins)?;
        Zone::for_config(&cfg)
    }
}

/// Who holds the name is said, and to a second worktree of the same project what gives it another.
#[test]
fn a_taken_name_says_who_has_it_and_what_to_write() {
    let w = World::new("taken");
    let (first, second) = (w.0.join("work/shop"), w.0.join("work/shared"));
    let said = || {
        super::name_taken(
            "shop",
            &second.to_string_lossy(),
            &first.to_string_lossy(),
            7,
        )
    };
    let other = said();
    assert!(
        other.contains("(daemon pid 7) — set a unique `stack"),
        "{other}"
    );
    let its = first.join(".git/worktrees/second");
    std::fs::create_dir_all(&its).unwrap();
    std::fs::write(its.join("commondir"), "../..").unwrap();
    std::fs::write(second.join(".git"), format!("gitdir: {}", its.display())).unwrap();
    let same = said();
    assert!(
        same.contains("(daemon pid 7). The two are git worktrees"),
        "{same}"
    );
    assert!(same.contains("`DOZE_STACK=shop-shared` in "), "{same}");
}

#[test]
fn no_project_is_called_shared() {
    let w = World::new("table");
    for (dir, stack, not) in [
        ("work/shop", Some("shared"), true),
        // The stack's name is a DNS label, so this is the same name.
        ("work/shop", Some("Shared"), true),
        ("work/shared", None, true),
        ("work/shared", Some("shared"), true),
        // The folder's name is the stack's only when doze.hcl gives none.
        ("work/shared", Some("shop"), false),
        ("work/shop", None, false),
        ("home/../work/shared", None, true),
    ] {
        // The name is as wrong on 127.0.0.1 as it is in the zone.
        for names in [true, false] {
            let line = stack.map_or_else(String::new, |s| format!("stack = \"{s}\"\n"));
            let hcl = format!("{line}defaults {{\n  names = {names}\n}}\n");
            let got = w.zone(dir, Some(&hcl)).map(drop);
            let want = if not {
                Err(refused(stack.is_none()))
            } else {
                Ok(())
            };
            assert_eq!(got, want, "{dir}: {hcl}");
        }
    }
}

/// Doze's own daemon starts from no file and makes no folder; one a person puts there is not read.
#[test]
fn the_daemon_of_the_shared_containers_is_called_shared_and_reads_no_file() {
    let w = World::new("own");
    let zone = w.zone("home/shared", None).unwrap();
    assert!(!w.0.join("home/shared").exists());
    assert_eq!(zone.stack, "shared");
    std::fs::create_dir(w.0.join("home/shared")).unwrap();
    w.zone("home/shared", Some("stack = \"mine\"\nnot hcl at all {"))
        .unwrap();
}

/// A project that keeps its own `home` cannot make itself that daemon.
#[test]
fn a_projects_own_home_does_not_make_it_that_daemon() {
    let w = World::new("own-home");
    let work = w.0.join("work").display().to_string().replace('\\', "/");
    let got = w.zone("work/shared", Some(&format!("home = \"{work}\"\n")));
    let why = got.map(drop).unwrap_err();
    assert!(why.contains("cannot have the folder above"), "{why}");
}

/// The front door listens at every address, so nothing else can have its port at its own.
#[test]
fn a_port_that_the_front_door_has_is_said_with_what_works_instead() {
    let at = |at: &str| doze_bind::Error {
        instance: "web".into(),
        source: doze_names::Error::Io(std::io::ErrorKind::AddrInUse.into()),
        at: Some(at.into()),
    };
    let doors = ["0.0.0.0:80", "0.0.0.0:443"];
    let said = |a: &str| super::front_door_has(&at(a), doors.into_iter());
    assert_eq!(
        said("web.shop.doze:80").unwrap(),
        "web cannot listen on web.shop.doze:80: doze's own front door has port 80, and only a web server with a \
         .doze name is reached through it. Give it another port (host_port = 8080 in a container), and it is reached at \
         web.shop.doze:8080"
    );
    assert!(
        said("web.shop.doze:443")
            .unwrap()
            .contains("host_port = 8443")
    );
    assert_eq!(said("web.shop.doze:8080"), None);
    assert_eq!(
        super::front_door_has(&at("web.shop.doze:80"), [].into_iter()),
        None
    );
}

/// Linux without the setup: a user may not have port 80, and the setup is what lets it.
#[test]
fn a_port_that_the_machine_keeps_from_its_users_is_said_with_what_helps() {
    let said = |at: &str| {
        super::not_allowed(&doze_bind::Error {
            instance: "web".into(),
            source: doze_names::Error::Io(std::io::ErrorKind::PermissionDenied.into()),
            at: Some(at.into()),
        })
    };
    assert_eq!(
        said("web.shop.doze:80").unwrap(),
        "web cannot listen on web.shop.doze:80: this machine keeps the ports below 1024 from its users. Set this machine \
         up for doze's names (doze doctor --fix), or give it another port (host_port = 8080 in a container)"
    );
    let off = said("127.0.0.1:443").unwrap();
    assert!(
        off.contains("users. Give it another port (host_port = 8443"),
        "{off}"
    );
    assert_eq!(said("web.shop.doze:8080"), None);
}
