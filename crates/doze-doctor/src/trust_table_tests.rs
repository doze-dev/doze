//! The state table of macOS's trust in doze's authority: every combination of the authority's files, this root in the
//! System keychain, its trust setting and another doze root of the same name, run against a stand-in keychain
//! (`doze_names::trust_store::fake`), never the real one. For each: doctor, the repair's plan and the https plan agree
//! on whether there is work; applying the plan reaches "trusted"; planning again finds nothing (nothing is done twice:
//! no second authority, no second add, no second dialog); no plan names another home's root; an authority is made only
//! when there was none; and a root no home stands for (doze made it, its key is gone) is a warning, never a failure, which the repair
//! removes once, while every root a home stands for is kept.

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

/// Another doze root of the same common name in the System keychain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Other {
    None,
    /// Admin-trusted, its home gone (the key with it): a leftover.
    Orphan,
    /// Trusted in the person's user domain, its home gone: a leftover too.
    UserOrphan,
    /// Held and not trusted, its home gone: nothing to say.
    Held,
    /// Trusted, the person's own `~/.doze` (this run's home is a `DOZE_HOME`).
    Live,
    /// Trusted, a home the person's `~/.doze/homes` records.
    Recorded,
    /// Trusted, this home's own rotated-out root (`previous.json`).
    Previous,
}

const OTHERS: [Other; 7] = [
    Other::None,
    Other::Orphan,
    Other::UserOrphan,
    Other::Held,
    Other::Live,
    Other::Recorded,
    Other::Previous,
];

#[derive(Debug, Clone, Copy)]
struct Case {
    files: Files,
    in_keychain: bool,
    trust: Trust,
    other: Other,
}

impl Case {
    fn https_work(self) -> bool {
        match self.files {
            Files::None => true,
            Files::Readable => self.trust == Trust::None,
            Files::Corrupt => false,
        }
    }

    /// Whether doctor warns of a leftover root.
    fn orphan(self) -> bool {
        matches!(self.other, Other::Orphan | Other::UserOrphan)
    }

    /// Whether the run also stops trusting this home's rotated-out root (the https plan does, with the new trust).
    fn untrusts_previous(self) -> bool {
        self.other == Other::Previous && self.https_work()
    }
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
                for other in OTHERS {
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
            by: doze_names::setup::By::Doze,
            leaves_older: false,
        },
        zone_off: false,
        homes: Ok(homes),
    }
}

fn pem(home: &Path) -> String {
    std::fs::read_to_string(ca_dir(home).join("root.crt")).unwrap()
}

fn fp(pem: &str) -> String {
    doze_names::trust_store::pem_fingerprint(pem).unwrap()
}

/// The other root: made in its home, put in the keychain with its trust, its home kept, recorded or gone.
fn other_root(root: &Path, c: Case, store: &mut Store) -> Option<String> {
    let home = match c.other {
        Other::None => return None,
        Other::Live => root.join("person/.doze"),
        Other::Recorded => root.join("recorded"),
        Other::Previous => root.join("home"),
        Other::Orphan | Other::UserOrphan | Other::Held => root.join("gone"),
    };
    Ca::load_or_create(&ca_dir(&home)).unwrap();
    let p = pem(&home);
    let f = fp(&p);
    store.certs.push(p);
    match c.other {
        Other::UserOrphan => drop(store.user.insert(f.clone())),
        Other::Held => {}
        _ => drop(store.admin.insert(f.clone())),
    }
    match c.other {
        Other::Orphan | Other::UserOrphan | Other::Held => std::fs::remove_dir_all(&home).unwrap(),
        Other::Recorded => {
            doze_names::known_homes::remember_in(&root.join("person/.doze"), &home);
        }
        Other::Previous => {
            Ca::rotate(&ca_dir(&home)).unwrap();
        }
        _ => {}
    }
    Some(f)
}

/// The machine and its keychain for a case; the other root's fingerprint when there is one.
fn arrange(root: &Path, c: Case) -> (Machine, Store, Option<String>) {
    let mut store = Store::default();
    let other_fp = other_root(root, c, &mut store);
    let person = root.join("person/.doze");
    let mut homes = vec![person.clone()];
    homes.extend(doze_names::known_homes::known(&person).unwrap());
    let m = machine(root, homes);
    let dir = ca_dir(m.home());
    match c.files {
        Files::None => {
            // A rotated-out root stays remembered (previous.json) with the current one gone.
            let _ = std::fs::remove_file(dir.join("root.crt"));
            let _ = std::fs::remove_file(dir.join("root.key"));
        }
        Files::Readable => {
            Ca::load_or_create(&dir).unwrap();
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
        .filter(|c| c.name.starts_with("names: earlier certificate"))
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

/// (a) doctor, the repair and the https plan agree, and a leftover is a warning with its fingerprint and name, never
/// part of a plan; (d) no plan names another home's root (this home's rotated-out one only to stop trusting it).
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
    assert_eq!(
        orphans.len(),
        usize::from(c.orphan()),
        "{label}: {orphans:?}"
    );
    for o in &orphans {
        let f = other_fp.unwrap();
        assert_eq!(
            o.state,
            State::Warn,
            "{label}: attention, never green, never failing"
        );
        assert!(o.ok, "{label}");
        assert_eq!(o.fix, Some(format!("{} {f}", https::FORGET)), "{label}");
        assert_eq!(
            o.detail,
            https::ORPHAN,
            "{label}: the line carries no fingerprint"
        );
        let more = o.more.join("\n");
        assert!(
            more.contains(f) && more.contains("doze local CA") && more.contains("valid from"),
            "{label}: {more}"
        );
    }
    if let Some(f) = other_fp {
        for p in &r.parts {
            let names_it = all_text(&p.plan).contains(f);
            // Only this home's rotated-out root, only to stop trusting it (a plan made before the authority is
            // made cannot name it yet; the one run after does), and a leftover only to remove it.
            assert!(
                !names_it
                    || (c.untrusts_previous() && p.kind == Kind::Https)
                    || (c.orphan() && p.kind == Kind::Forget),
                "{label}: {:?}",
                p.kind
            );
        }
    }
}

/// The bug reported on 2026-11-28: the root in the keychain, untrusted. All that is left is the person's trust, which
/// is work: no root script for it (no admin prompt), and a part for the person.
fn only_the_persons_trust(c: Case, r: &Repair) {
    if !(c.files == Files::Readable && c.in_keychain && c.trust == Trust::None) {
        return;
    }
    let p = part(r, Kind::Https).unwrap();
    if c.other != Other::Previous {
        assert!(p.script.trim().is_empty(), "{c:?}: {}", p.script);
    }
    assert!(p.as_user.contains("add-trusted-cert -d"), "{c:?}");
    assert!(
        r.one().unwrap().as_user.contains("add-trusted-cert -d"),
        "{c:?}"
    );
}

/// (b) applied, the machine is trusted, one dialog per trust set or removed and one add only for a root the keychain
/// did not hold; another home's root, and a leftover, are as they were.
fn applied(m: &Machine, c: Case, mut r: Repair, other_fp: Option<&str>) {
    let label = format!("{c:?}");
    let before = fake::with(|s| s.clone()).unwrap();
    r.prepare(m).unwrap();
    if let Some(one) = r.one() {
        apply(&one);
    }
    r.after(m, std::time::Duration::ZERO).unwrap();
    let ran = fake::with(|s| s.clone()).unwrap();
    if c.files != Files::Corrupt {
        assert_eq!(https_check(m).state, State::Ok, "{label}: {:?}", ran.ran);
    }
    assert!(
        orphan_checks(m).is_empty(),
        "{label}: a leftover is removed"
    );
    assert!(
        !doze_names::setup::forget::files_dir(m.home()).exists(),
        "{label}: the files written for the removal are gone"
    );
    if let Some(f) = other_fp.filter(|_| c.orphan()) {
        let held = ran.held().iter().any(|h| h == f);
        assert!(!ran.trusted(f) && !held, "{label}: {:?}", ran.ran);
    }
    if let Some(f) = other_fp.filter(|_| !c.untrusts_previous() && !c.orphan()) {
        let held = |s: &Store| s.held().iter().any(|h| h == f);
        assert_eq!(held(&ran), held(&before), "{label}");
        assert_eq!(ran.trusted(f), before.trusted(f), "{label}: {:?}", ran.ran);
    }
    let needs_add = c.files == Files::None || (c.https_work() && !c.in_keychain);
    assert_eq!(ran.adds, usize::from(needs_add), "{label}: {:?}", ran.ran);
    assert_eq!(
        ran.dialogs,
        usize::from(c.https_work())
            + usize::from(c.untrusts_previous())
            + match c.other {
                Other::Orphan => 1,
                // Its admin setting is asked about first (the stand-in counts that dialog), then the person's own.
                Other::UserOrphan => 2,
                _ => 0,
            },
        "{label}: {:?}",
        ran.ran
    );
}

fn creates(m: &Machine) -> usize {
    doze_names::ca_history::last(&ca_dir(m.home()), 100)
        .iter()
        .filter(|l| l.contains(" create "))
        .count()
}

/// (c) planned again, nothing more for trust; (e) an authority made only when there was none.
fn nothing_twice(m: &Machine, c: Case, was: Option<Vec<u8>>, made_before: usize) {
    let again = plan(m, None);
    assert!(
        part(&again, Kind::Https).is_none() && part(&again, Kind::Forget).is_none(),
        "{c:?}: {:?}",
        again.parts
    );
    let now = std::fs::read(ca_dir(m.home()).join("root.crt")).ok();
    if c.files == Files::None {
        assert!(now.is_some(), "{c:?}: made");
        assert_eq!(creates(m), made_before + 1, "{c:?}: made once");
    } else {
        assert_eq!(now, was, "{c:?}: never remade");
        assert_eq!(creates(m), made_before, "{c:?}: never made");
    }
}

#[test]
fn every_state_of_macos_trust_is_planned_once_and_reaches_trusted() {
    for c in cases() {
        let dir = tempfile::tempdir().unwrap();
        let (m, store, other_fp) = arrange(dir.path(), c);
        let was = std::fs::read(ca_dir(m.home()).join("root.crt")).ok();
        let made_before = creates(&m);
        fake::install(store);
        let r = plan(&m, None);
        agree(&m, c, &r, other_fp.as_deref());
        only_the_persons_trust(c, &r);
        applied(&m, c, r, other_fp.as_deref());
        nothing_twice(&m, c, was, made_before);
        fake::take();
    }
}

/// The settle loop asks again until macOS answers yes, with no real sleep: a trust that takes on the third look is
/// trusted; one that never does is asked once and then `polls` more times.
#[test]
fn the_trust_wait_asks_again_until_macos_answers() {
    let (mut looks, mut pauses) = (0, 0);
    assert!(doze_names::trust_store::settle_polls(
        || {
            looks += 1;
            looks >= 3
        },
        30,
        || pauses += 1
    ));
    assert_eq!((looks, pauses), (3, 2));
    let (mut looks, mut pauses) = (0, 0);
    assert!(!doze_names::trust_store::settle_polls(
        || {
            looks += 1;
            false
        },
        4,
        || pauses += 1
    ));
    assert_eq!((looks, pauses), (5, 4));
}
