//! The state table of macOS's trust in doze's authority: every combination of the authority's files, this root in the
//! System keychain, its trust setting and another doze root of the same name, run against a stand-in keychain
//! (`doze_names::trust_store::fake`), never the real one. For each: doctor, the repair's plan and the https plan agree
//! on whether there is work; applying the plan reaches "trusted"; planning again finds nothing (nothing is done twice:
//! no second authority, no second add, no second dialog); no plan names another live home's root; and an authority is
//! made only when there was none.

use super::*;
use crate::{Check, State, https, names};
use doze_names::ca::{Ca, ca_dir};
use doze_names::setup::{Daemon, Os, Paths, Setup};
use doze_names::trust_store::fake::{self, Store};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Files {
    None,
    Readable,
    Corrupt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trust {
    None,
    Admin,
    User,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Other {
    None,
    /// Trusted, its home gone (the key with it).
    Orphan,
    /// Trusted, used by another live home.
    Live,
}

#[derive(Debug, Clone, Copy)]
struct Case {
    files: Files,
    in_keychain: bool,
    trust: Trust,
    other: Other,
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for files in [Files::None, Files::Readable, Files::Corrupt] {
        for in_keychain in [false, true] {
            for trust in [Trust::None, Trust::Admin, Trust::User] {
                // Without a readable root there is no "this root" to hold or trust.
                if files != Files::Readable && (in_keychain || trust != Trust::None) {
                    continue;
                }
                for other in [Other::None, Other::Orphan, Other::Live] {
                    out.push(Case {
                        files,
                        in_keychain,
                        trust,
                        other,
                    });
                }
            }
        }
    }
    out
}

fn machine(root: &Path, homes: Vec<PathBuf>) -> Machine {
    Machine {
        setup: Setup {
            os: Os::Mac,
            paths: Paths::under(root),
            home: root.join("home"),
            daemon: Daemon {
                program: "/opt/doze/bin/doze".into(),
                args: vec![doze_names::HELPER_ARG.into()],
            },
            user: Some((501, 20)),
        },
        zone_off: false,
        homes,
    }
}

fn pem(home: &Path) -> String {
    std::fs::read_to_string(ca_dir(home).join("root.crt")).unwrap()
}

fn fp(pem: &str) -> String {
    doze_names::trust_store::pem_fingerprint(pem).unwrap()
}

/// The machine and its keychain for a case; the other root's fingerprint when there is one.
fn arrange(root: &Path, c: Case) -> (Machine, Store, Option<String>) {
    let mut store = Store::default();
    let mut homes = Vec::new();
    let mut other_fp = None;
    if c.other != Other::None {
        let other = root.join(if c.other == Other::Live {
            "live"
        } else {
            "gone"
        });
        Ca::load_or_create(&ca_dir(&other)).unwrap();
        let p = pem(&other);
        let f = fp(&p);
        store.certs.push(p);
        store.admin.insert(f.clone());
        other_fp = Some(f);
        if c.other == Other::Live {
            homes.push(other);
        } else {
            std::fs::remove_dir_all(&other).unwrap();
        }
    }
    let m = machine(root, homes);
    match c.files {
        Files::None => {}
        Files::Readable => {
            Ca::load_or_create(&ca_dir(m.home())).unwrap();
            let p = pem(m.home());
            let f = fp(&p);
            if c.in_keychain {
                store.certs.push(p);
            }
            match c.trust {
                Trust::None => {}
                Trust::Admin => drop(store.admin.insert(f)),
                Trust::User => drop(store.user.insert(f)),
            }
        }
        Files::Corrupt => {
            let dir = ca_dir(m.home());
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("root.crt"), "not a certificate").unwrap();
            std::fs::write(dir.join("root.key"), "not a key").unwrap();
        }
    }
    (m, store, other_fp)
}

fn https_check(m: &Machine) -> Check {
    names::checks(m)
        .into_iter()
        .find(|c| c.name == https::NAME)
        .unwrap()
}

fn orphan_checks(m: &Machine) -> Vec<Check> {
    names::checks(m)
        .into_iter()
        .filter(|c| c.name.starts_with("names: old certificate "))
        .collect()
}

fn part(r: &Repair, kind: Kind) -> Option<&Plan> {
    r.parts.iter().find(|p| p.kind == kind).map(|p| &p.plan)
}

fn all_text(p: &Plan) -> String {
    format!(
        "{}\n{}\n{}\n{}",
        p.what, p.as_user_before, p.script, p.as_user
    )
}

fn apply(p: &Plan) {
    for part in [&p.as_user_before, &p.script, &p.as_user] {
        fake::with(|s| s.apply(part)).unwrap().unwrap();
    }
}

impl Case {
    fn https_work(self) -> bool {
        match self.files {
            Files::None => true,
            Files::Readable => self.trust == Trust::None,
            Files::Corrupt => false,
        }
    }

    fn orphan(self) -> bool {
        self.other == Other::Orphan
    }
}

/// (a) doctor, the repair and the https plan agree; (d) no plan names another live home's root.
fn agree(m: &Machine, c: Case, r: &Repair, other_fp: Option<&str>) {
    let label = format!("{c:?}");
    let check = https_check(m);
    assert_eq!(
        check.state == State::Fail,
        c.https_work() || c.files == Files::Corrupt,
        "{label}: {check:?}"
    );
    assert_eq!(
        part(r, Kind::Https).is_some(),
        c.https_work(),
        "{label}: {:?}",
        r.parts
    );
    assert_eq!(https::plan(m).is_some(), c.https_work(), "{label}");
    assert_eq!(
        r.cannot.iter().any(|w| w.contains("certificate authority")),
        c.files == Files::Corrupt,
        "{label}: {:?}",
        r.cannot
    );
    let orphans = orphan_checks(m);
    assert_eq!(orphans.len(), usize::from(c.orphan()), "{label}");
    assert_eq!(part(r, Kind::Orphans).is_some(), c.orphan(), "{label}");
    assert!(
        orphans
            .iter()
            .all(|o| o.detail.contains(https::ORPHAN) && o.fix.as_deref() == Some(crate::FIX_HTTPS)),
        "{label}"
    );
    if let Some(f) = other_fp {
        for p in &r.parts {
            let names_it = all_text(&p.plan).contains(f);
            assert_eq!(
                names_it,
                c.orphan() && p.kind == Kind::Orphans,
                "{label}: {:?}",
                p.kind
            );
        }
    }
}

/// The bug of 2026-11-28: the root in the keychain, untrusted. All that is left is the person's trust, which is work:
/// no root script for it (no admin prompt), and a part for the person.
fn only_the_persons_trust(c: Case, r: &Repair) {
    if !(c.files == Files::Readable && c.in_keychain && c.trust == Trust::None) {
        return;
    }
    let p = part(r, Kind::Https).unwrap();
    assert!(p.script.trim().is_empty(), "{c:?}: {}", p.script);
    assert!(p.as_user.contains("add-trusted-cert -d"), "{c:?}");
    assert!(
        r.one().unwrap().as_user.contains("add-trusted-cert -d"),
        "{c:?}"
    );
}

/// (b) applied, the machine is trusted and the leftover gone, with one dialog per trust set or removed and one add
/// only for a root the keychain did not hold.
fn applied(m: &Machine, c: Case, mut r: Repair, other_fp: Option<&str>) {
    let label = format!("{c:?}");
    r.prepare(m).unwrap();
    if let Some(one) = r.one() {
        apply(&one);
    }
    r.after(m, std::time::Duration::ZERO).unwrap();
    let ran = fake::with(|s| s.clone()).unwrap();
    if c.files != Files::Corrupt {
        assert_eq!(https_check(m).state, State::Ok, "{label}: {:?}", ran.ran);
    }
    assert!(orphan_checks(m).is_empty(), "{label}");
    if let Some(f) = other_fp.filter(|_| c.other == Other::Live) {
        assert!(
            ran.held().iter().any(|h| h == f) && ran.trusted(f),
            "{label}: the live home's root stays"
        );
    }
    let needs_add = c.files == Files::None || (c.https_work() && !c.in_keychain);
    assert_eq!(ran.adds, usize::from(needs_add), "{label}: {:?}", ran.ran);
    assert_eq!(
        ran.dialogs,
        usize::from(c.https_work()) + usize::from(c.orphan()),
        "{label}: {:?}",
        ran.ran
    );
}

/// (c) planned again, nothing more for trust; (e) an authority made only when there was none.
fn nothing_twice(m: &Machine, c: Case, was: Option<Vec<u8>>) {
    let again = plan(m, None);
    assert!(
        part(&again, Kind::Https).is_none(),
        "{c:?}: {:?}",
        again.parts
    );
    assert!(part(&again, Kind::Orphans).is_none(), "{c:?}");
    let now = std::fs::read(ca_dir(m.home()).join("root.crt")).ok();
    if c.files == Files::None {
        assert!(now.is_some(), "{c:?}: made");
        let made = doze_names::ca_history::last(&ca_dir(m.home()), 10);
        assert_eq!(
            made.iter().filter(|l| l.contains(" create ")).count(),
            1,
            "{c:?}: {made:?}"
        );
    } else {
        assert_eq!(now, was, "{c:?}: never remade");
    }
}

#[test]
fn every_state_of_macos_trust_is_planned_once_and_reaches_trusted() {
    for c in cases() {
        let dir = tempfile::tempdir().unwrap();
        let (m, store, other_fp) = arrange(dir.path(), c);
        let was = std::fs::read(ca_dir(m.home()).join("root.crt")).ok();
        fake::install(store);
        let r = plan(&m, None);
        agree(&m, c, &r, other_fp.as_deref());
        only_the_persons_trust(c, &r);
        applied(&m, c, r, other_fp.as_deref());
        nothing_twice(&m, c, was);
        fake::take();
    }
}
