//! The path check's table: every place a terminal may find doze, against this doze's program.
#![allow(clippy::unwrap_used)]

use super::{NAME, check};
use crate::{Machine, State};
use doze_names::setup::{Daemon, Os, Paths, Setup};
use std::path::Path;

fn machine(root: &Path, os: Os) -> Machine {
    Machine {
        setup: Setup {
            os,
            paths: Paths::under(root),
            home: root.join("home"),
            daemon: Daemon {
                program: "/opt/doze/bin/doze".into(),
                args: Vec::new(),
            },
            user: Some((501, 20)),
            by: doze_names::setup::By::Doze,
            leaves_older: false,
        },
        zone_off: false,
        homes: Ok(Vec::new()),
    }
}

fn file(p: &Path) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, "").unwrap();
}

#[test]
fn each_place_a_terminal_finds_doze_has_one_verdict_and_fix() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let m = machine(root, Os::Mac);
    let own = root.join("Applications/Doze.app/Contents/MacOS/doze-app");
    file(&own);
    let link_fix = format!(
        "sudo ln -sf {} {}",
        own.display(),
        m.paths().path_link.display()
    );

    // Nowhere: a warning, and the link is its fix.
    let c = check(&m, Some(&own), None).unwrap();
    assert_eq!((c.name.as_str(), c.state), (NAME, State::Warn));
    assert!(c.ok, "a warning works and wants a look");
    assert_eq!(c.fix.as_deref(), Some(link_fix.as_str()));

    // Homebrew's doze and no link: another doze, and the link is the fix.
    file(&m.paths().homebrew_doze);
    let c = check(&m, Some(&own), None).unwrap();
    assert_eq!(c.state, State::Warn);
    assert!(c.detail.contains("another doze"), "{}", c.detail);
    assert!(
        !c.detail.contains(", older"),
        "nothing ran it: {}",
        c.detail
    );
    assert_eq!(c.fix.as_deref(), Some(link_fix.as_str()));

    #[cfg(unix)]
    {
        // The link in place, Homebrew first on the PATH: the link cannot help, so no fix; the line says what to do.
        std::fs::create_dir_all(m.paths().path_link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&own, &m.paths().path_link).unwrap();
        let brew = m.paths().homebrew_doze.parent().unwrap().as_os_str();
        let c = check(&m, Some(&own), Some(brew)).unwrap();
        assert_eq!((c.state, c.fix.as_deref()), (State::Warn, None));
        assert!(c.detail.contains("first on PATH"), "{}", c.detail);

        // The link first: this doze.
        let c = check(&m, Some(&own), None).unwrap();
        assert_eq!((c.state, c.fix.as_deref()), (State::Ok, None));
        assert!(c.detail.ends_with("this doze"), "{}", c.detail);
    }

    // No program to name, or a system doze does not link itself on: no line.
    assert!(check(&m, None, None).is_none());
    assert!(check(&m, Some(&root.join("gone")), None).is_none());
    assert!(check(&machine(root, Os::Windows), Some(&own), None).is_none());
}
