//! A file that says which certificates are in use and cannot be read, for the check, the plan and what is said of its
//! parts: the certificate of a home that is there is never offered. A folder in the file's place cannot be read as one
//! on any system.

use super::*;
use crate::heal::Came;
use crate::{Check, State, https, other_homes};
use doze_names::ca::{Ca, ca_dir};
use doze_names::setup::{Daemon, Os, Paths, Setup};
use doze_names::trust_store::fake::{self, Store};
use std::path::{Path, PathBuf};

/// This home and another that the person's file records, both with a root that is trusted.
struct Scene {
    dir: tempfile::TempDir,
    other: PathBuf,
    root: String,
}

fn trusted(home: &Path, store: &mut Store) -> String {
    Ca::load_or_create(&ca_dir(home)).unwrap();
    let pem = std::fs::read_to_string(ca_dir(home).join("root.crt")).unwrap();
    let root = doze_names::trust_store::pem_fingerprint(&pem).unwrap();
    store.certs.push(pem);
    store.admin.insert(root.clone());
    root
}

impl Scene {
    fn new() -> Scene {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::default();
        let other = dir.path().join("other");
        trusted(&dir.path().join("home"), &mut store);
        let root = trusted(&other, &mut store);
        doze_names::known_homes::remember_in(&dir.path().join("person"), &other);
        fake::install(store);
        Scene { dir, other, root }
    }

    /// The machine as looked at now, as each run of doze does.
    fn machine(&self) -> Machine {
        let (at, home) = (self.dir.path(), self.dir.path().join("home"));
        Machine {
            homes: other_homes(Some(at.join("person")), &home),
            setup: Setup {
                os: Os::Mac,
                paths: Paths::under(at),
                home,
                daemon: Daemon {
                    program: "/opt/doze/bin/doze".into(),
                    args: vec![doze_names::HELPER_ARG.into()],
                },
                user: Some((501, 20)),
                by: doze_names::setup::By::Doze,
                leaves_older: false,
            },
            zone_off: false,
        }
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        fake::take();
    }
}

/// `file` with a folder in its place.
fn unreadable(file: &Path) {
    std::fs::remove_file(file).unwrap();
    std::fs::create_dir(file).unwrap();
}

fn forget(m: &Machine) -> (Option<Part>, Came) {
    let mut r = plan(m, None);
    let came = crate::heal::report(&r, m, &[], false);
    let part = r.parts.iter().position(|p| p.kind == Kind::Forget);
    let its = came
        .into_iter()
        .find(|i| i.part.starts_with("earlier doze certificates"));
    (part.map(|at| r.parts.remove(at)), its.unwrap().came)
}

/// Nothing is offered, and it is said which file could not be read.
fn says_only(m: &Machine, file: &Path) {
    let path = doze_os::fs::shown(file);
    let lines: Vec<Check> = https::orphan_checks(m);
    let [line] = lines.as_slice() else {
        panic!("{lines:?}");
    };
    assert_eq!((line.state, line.ok), (State::Warn, true), "{line:?}");
    assert!(
        line.detail.contains(&path) && line.fix.is_none(),
        "{line:?}"
    );
    let (part, came) = forget(m);
    assert!(part.is_none(), "{part:?}");
    assert!(
        matches!(&came, Came::Skipped(why) if why.contains(&path)),
        "{came:?}"
    );
}

#[test]
fn with_the_list_of_homes_unread_no_certificate_is_a_leftover() {
    let s = Scene::new();
    assert!(https::orphan_checks(&s.machine()).is_empty(), "it is known");
    let list = s.dir.path().join("person").join("homes");
    unreadable(&list);
    says_only(&s.machine(), &list);
}

/// Each run reads the list, and the certificates again for its plan: what the first look could read says nothing of the
/// second.
#[test]
fn what_cannot_be_read_at_the_second_look_is_not_offered_then() {
    let s = Scene::new();
    // Not written down, so it is a leftover as far as is known.
    let list = s.dir.path().join("person").join("homes");
    std::fs::write(&list, "").unwrap();
    let before = s.machine();
    let lines = https::orphan_checks(&before);
    assert!(
        lines.iter().any(|c| c.more.join("\n").contains(&s.root)),
        "{lines:?}"
    );
    assert!(forget(&before).0.is_some());
    unreadable(&list);
    says_only(&s.machine(), &list);
    // The list can be read, and by the time of the plan the certificate of a home on it cannot.
    std::fs::remove_dir(&list).unwrap();
    doze_names::known_homes::remember_in(&s.dir.path().join("person"), &s.other);
    let m = s.machine();
    assert!(https::orphan_checks(&m).is_empty());
    for file in ["root.crt", "previous.json"] {
        let file = ca_dir(&s.other).join(file);
        let _ = std::fs::write(&file, "[]");
        unreadable(&file);
        says_only(&m, &file);
        std::fs::remove_dir(&file).unwrap();
    }
}
