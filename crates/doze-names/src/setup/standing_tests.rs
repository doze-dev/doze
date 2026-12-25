//! Every way the installed network daemon can stand against this program's, and what setup then does: never an older one
//! over a newer, never another program's of the same version swapped back and forth by `dzc`, and never the same work
//! twice.

use super::*;
use crate::setup::{Daemon, Os, Paths, Setup, fake};
use std::cmp::Ordering;

const OURS: (u32, u32) = (9, 2);

/// Every combination of the daemon's version, the repair helper's, the program's build and who asks.
#[test]
fn a_newer_daemon_is_never_old_and_an_older_one_never_current() {
    let mut rows = 0;
    for netd in [0, 8, 9, 10] {
        for fixd in [None, Some(1), Some(2), Some(3)] {
            for build in [Build::Same, Build::Missing, Build::Other, Build::Unknown] {
                for by in [By::Doze, By::Containers] {
                    let i = Installed { netd, fixd, build };
                    let got = standing(i, OURS, by);
                    let newer =
                        netd > OURS.0 || (netd == OURS.0 && fixd.is_some_and(|f| f > OURS.1));
                    let what = format!("{i:?} {by:?}: {got:?}");
                    match (netd.cmp(&OURS.0), build) {
                        // No program: nothing newer to keep.
                        (_, Build::Missing) => assert_ne!(got, NetdState::Newer, "{what}"),
                        _ if newer => assert_eq!(got, NetdState::Newer, "{what}"),
                        (Ordering::Less, _) => {
                            assert_eq!(got, NetdState::Old(by.older_netd()), "{what}");
                        }
                        (_, Build::Same) => assert_eq!(got, NetdState::Current, "{what}"),
                        (_, Build::Other) if by == By::Containers => {
                            assert_eq!(got, NetdState::Current, "{what}");
                        }
                        _ => assert_eq!(got, NetdState::Old(by.older_build()), "{what}"),
                    }
                    rows += 1;
                }
            }
        }
    }
    assert_eq!(rows, 128);
}

#[test]
fn a_job_says_its_version_and_whose_names_it_serves() {
    let dir = Scratch::new("job");
    let s = dir.setup(By::Doze);
    let job = crate::setup::mac::launchd_plist(&s, 501, 20);
    assert_eq!(
        version_in(&job, "DOZE_NETD_VERSION").to_string(),
        crate::netd::VERSION_DARWIN
    );
    assert_eq!(version_in(&job, "DOZE_FIXD_VERSION"), 0, "not in this job");
    assert_eq!(version_in("<plist/>", "DOZE_NETD_VERSION"), 0);
    assert_eq!(home_in(&job), Some(s.home.clone()));
    let mut odd = s;
    odd.home = PathBuf::from("/Users/a & b/<x>/.doze");
    let job = crate::setup::mac::launchd_plist(&odd, 501, 20);
    assert_eq!(home_in(&job), Some(odd.home));
    assert_eq!(home_in("<plist/>"), None);
}

/// A temporary Mac: its root, the program that is run, and a network daemon that is down until a script starts it.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("doze-standing-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::listen::pretend_served(Some(false));
        Scratch(dir)
    }

    /// Setup as `by` runs it: its program is this test, which carries this build's id.
    fn setup(&self, by: By) -> Setup {
        Setup {
            os: Os::Mac,
            paths: Paths::under(&self.0),
            home: self.0.join("home"),
            daemon: Daemon {
                program: std::env::current_exe().unwrap(),
                args: vec![crate::HELPER_ARG.into()],
            },
            user: Some((501, 20)),
            by,
        }
    }

    /// Runs what setup plans; whether there was anything.
    fn install(&self, s: &Setup) -> bool {
        match s.install_plan().unwrap() {
            Some(plan) => {
                fake::apply(s, &self.0, &plan.script).unwrap();
                true
            }
            None => false,
        }
    }

    fn helper(&self, s: &Setup) -> Vec<u8> {
        std::fs::read(&s.paths.helper).unwrap_or_default()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        crate::listen::pretend_served(None);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What was on the machine before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Before {
    Nothing,
    /// This version, by the other program's build of it.
    OtherBuild,
    Older,
    Newer,
    /// The route alone, from a setup half taken away.
    RouteOnly,
}

/// What is wrong around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    StaleRoute,
    NoRoute,
    Down,
}

/// A program of another build: a marker of its own, made at run time (a literal would be this test's own marker).
fn other_program() -> Vec<u8> {
    let id = format!("{:016x};", 0x0123_4567_89ab_cdef_u64);
    ["DOZE-NETD", "-BUILD=", &id].concat().into_bytes()
}

fn arrange(dir: &Scratch, s: &Setup, before: Before, fault: Fault) {
    let route = s.paths.resolver_dir.join(crate::SUFFIX);
    if before == Before::RouteOnly {
        std::fs::create_dir_all(&s.paths.resolver_dir).unwrap();
        let port = crate::here::resolver_port();
        std::fs::write(&route, format!("nameserver 127.0.0.1\nport {port}\n")).unwrap();
        return;
    }
    if before == Before::Nothing {
        return;
    }
    assert!(dir.install(s));
    let ours = format!("<string>{}</string></dict>", crate::netd::VERSION_DARWIN);
    let theirs = match before {
        Before::Older => "<string>3</string></dict>",
        Before::Newer => "<string>4000</string></dict>",
        _ => ours.as_str(),
    };
    let job = std::fs::read_to_string(&s.paths.launchd_job).unwrap();
    assert!(job.contains(&ours));
    std::fs::write(&s.paths.launchd_job, job.replace(&ours, theirs)).unwrap();
    std::fs::write(&s.paths.helper, other_program()).unwrap();
    match fault {
        Fault::None => {}
        Fault::StaleRoute => std::fs::write(&route, "nameserver 127.0.0.1\nport 9\n").unwrap(),
        Fault::NoRoute => std::fs::remove_file(&route).unwrap(),
        Fault::Down => crate::listen::pretend_served(Some(false)),
    }
}

/// Every state a Mac can be found in, set up by either program: afterwards everything is in place, a second run has
/// nothing to do, a newer daemon is still the one that was there, and `dzc` left doze's alone.
#[test]
fn setup_from_every_state_ends_in_place_and_does_nothing_twice() {
    let before = [
        Before::Nothing,
        Before::OtherBuild,
        Before::Older,
        Before::Newer,
        Before::RouteOnly,
    ];
    let faults = [Fault::None, Fault::StaleRoute, Fault::NoRoute, Fault::Down];
    for (n, was) in before.into_iter().enumerate() {
        for (k, fault) in faults.into_iter().enumerate() {
            for by in [By::Doze, By::Containers] {
                let dir = Scratch::new(&format!("table-{n}-{k}-{by:?}"));
                let s = dir.setup(by);
                arrange(&dir, &s, was, fault);
                let what = format!("{was:?} {fault:?} by {by:?}");
                let keeps =
                    was == Before::Newer || (was == Before::OtherBuild && by == By::Containers);
                let worked = dir.install(&s);
                assert_eq!(worked, !(keeps && fault == Fault::None), "{what}");
                assert!(s.check().ok(), "{what}: {}", s.check());
                assert_eq!(dir.helper(&s) == other_program(), keeps, "{what}");
                assert!(!dir.install(&s), "{what}: a second run has work to do");
            }
        }
    }
}

/// Installed by one and then the other, in either order, and taken away from any state, twice.
#[test]
fn either_program_first_there_is_one_setup_and_it_goes_whole() {
    for (first, second) in [
        (By::Doze, By::Containers),
        (By::Containers, By::Doze),
        (By::Containers, By::Containers),
    ] {
        let dir = Scratch::new(&format!("orders-{first:?}-{second:?}"));
        assert!(dir.install(&dir.setup(first)));
        let s = dir.setup(second);
        assert!(
            !dir.install(&s),
            "{first:?} then {second:?}: the same build"
        );
        for _ in 0..2 {
            let un = s.uninstall_plan().unwrap();
            fake::apply(&s, &dir.0, &un.script).unwrap();
            let p = &s.paths;
            for gone in [&p.launchd_job, &p.fixd_job, &p.helper] {
                assert!(!gone.exists(), "{}", gone.display());
            }
            assert!(!crate::here::routed(&p.resolver_dir));
            assert!(!s.check().ok());
        }
        assert!(dir.install(&s), "and it can be set up again");
    }
}

/// One home is served at a time: `dzc` never takes another home's, and nobody takes a newer daemon's.
#[test]
fn another_homes_names_are_not_taken() {
    for (by, newer, taken) in [
        (By::Containers, false, false),
        (By::Containers, true, false),
        (By::Doze, true, false),
        (By::Doze, false, true),
    ] {
        let dir = Scratch::new(&format!("another-{by:?}-{newer}"));
        let theirs = Setup {
            home: dir.0.join("another"),
            ..dir.setup(By::Doze)
        };
        let was = if newer {
            Before::Newer
        } else {
            Before::OtherBuild
        };
        arrange(&dir, &theirs, was, Fault::None);
        crate::listen::pretend_served(Some(false));
        let s = dir.setup(by);
        assert_eq!(s.serves_another(), Some(theirs.home));
        assert_eq!(s.install_plan().is_ok(), taken, "{by:?}, newer: {newer}");
    }
}
