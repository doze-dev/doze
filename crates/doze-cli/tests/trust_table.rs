//! The state table of macOS's trust in doze's authority, through the CLI in process against a stand-in keychain
//! (`doze_names::trust_store::fake`; the fake host applies each plan to it): for every combination of the authority's
//! files, this root in the keychain, its trust setting and another doze root of the same name, `doze doctor --json`,
//! `doze dns-setup --dry-run --json` and the app's model of the repair agree on whether there is work; `doze dns-setup`
//! reaches "trusted"; and the dry run after it finds nothing more for trust (nothing is done twice). doze-doctor's
//! `trust_table_tests.rs` holds the plans themselves to the same table on every system.
#![cfg(target_os = "macos")] // WHY: the machine here is native, and only macOS plans its trust this way
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/setup.rs"]
#[allow(dead_code)] // WHY: the transcripts' daemon helpers are not used here
mod setup;

use doze_cli::Terminals;
use doze_names::ca::{Ca, ca_dir};
use doze_names::trust_store::fake::{self, Store};
use fixture::{FakeHost, Ran, Sandbox};
use std::path::Path;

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
    Orphan,
    Live,
}

fn doze(sb: &Sandbox, host: &FakeHost, args: &[&str]) -> Ran {
    fixture::run(sb, host, Terminals::default(), false, args)
}

fn json(r: &Ran) -> serde_json::Value {
    serde_json::from_str(&r.stdout).unwrap_or_else(|e| panic!("{e}: {}", r.stdout))
}

fn pem(home: &Path) -> String {
    std::fs::read_to_string(ca_dir(home).join("root.crt")).unwrap()
}

/// The https check and the leftover-root checks, as doctor's `--json` says them.
fn doctor(sb: &Sandbox, host: &FakeHost) -> (bool, usize, String) {
    let ran = doze(sb, host, &["doctor", "--json"]);
    let d =
        doze_desk::library::parse_doctor(&ran.stdout).unwrap_or_else(|| panic!("{}", ran.stdout));
    let https_ok = d
        .checks
        .iter()
        .find(|c| c.name == doze_desk::library::HTTPS)
        .unwrap_or_else(|| panic!("{}", ran.stdout))
        .ok;
    let orphans = d
        .checks
        .iter()
        .filter(|c| c.name.starts_with("earlier certificate"))
        .count();
    // The app's model of the repair: the names step is there whenever a names part fails.
    let parts = doze_desk::settings::machine::parts(&d);
    let steps = doze_desk::settings::repair::steps(&parts, None);
    let failing_https = parts
        .iter()
        .any(|p| p.name == doze_desk::library::HTTPS && !p.ok);
    assert_eq!(failing_https, !https_ok);
    // A leftover root wants a look (never a green dot), with its removal as the fix the app's Fix everything runs.
    let earlier: Vec<_> = parts
        .iter()
        .filter(|p| p.name.starts_with("earlier certificate"))
        .collect();
    assert!(
        earlier
            .iter()
            .all(|p| p.ok && p.attention && p.fix.starts_with("doze trust --forget ")),
        "{}",
        ran.stdout
    );
    if !earlier.is_empty() {
        assert!(
            steps
                .iter()
                .any(|s| s.args.first().is_some_and(|a| a == "dns-setup"))
        );
    }
    if !https_ok {
        assert!(
            steps
                .iter()
                .any(|s| s.args.first().is_some_and(|a| a == "dns-setup"))
        );
    }
    (https_ok, orphans, ran.stdout)
}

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

    fn orphan(self) -> bool {
        self.other == Other::Orphan
    }
}

#[test]
fn doctor_the_dry_run_and_the_run_agree_on_every_state_of_macos_trust() {
    for files in [Files::None, Files::Readable, Files::Corrupt] {
        for in_keychain in [false, true] {
            for trust in [Trust::None, Trust::Admin, Trust::User] {
                if files != Files::Readable && (in_keychain || trust != Trust::None) {
                    continue;
                }
                for other in [Other::None, Other::Orphan, Other::Live] {
                    one(Case {
                        files,
                        in_keychain,
                        trust,
                        other,
                    });
                }
            }
        }
    }
}

/// The other root, when there is one: in the keychain and trusted, its home live (the person's own) or gone (a
/// leftover: warned about, never touched).
fn other_root(c: Case, sb: &Sandbox, person: &Path, store: &mut Store) -> Option<String> {
    if c.other == Other::None {
        return None;
    }
    let home = if c.other == Other::Live {
        person.join(".doze")
    } else {
        sb.root.join("gone")
    };
    Ca::load_or_create(&ca_dir(&home)).unwrap();
    let p = pem(&home);
    let f = fake::fingerprint(&p).unwrap();
    store.certs.push(p);
    store.admin.insert(f.clone());
    if c.orphan() {
        std::fs::remove_dir_all(&home).unwrap();
    }
    Some(f)
}

/// This home's authority as the case has it.
fn this_root(c: Case, home: &Path, store: &mut Store) {
    match c.files {
        Files::None => {}
        Files::Readable => {
            Ca::load_or_create(&ca_dir(home)).unwrap();
            let p = pem(home);
            let f = fake::fingerprint(&p).unwrap();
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
            std::fs::create_dir_all(ca_dir(home)).unwrap();
            std::fs::write(ca_dir(home).join("root.crt"), "x").unwrap();
            std::fs::write(ca_dir(home).join("root.key"), "x").unwrap();
        }
    }
}

/// (a) doctor, the dry run (its JSON) and the app's model agree; (d) another live home's root is never named, a
/// leftover's only to remove it.
fn agree(c: Case, sb: &Sandbox, host: &FakeHost, other_fp: Option<&str>) {
    let (https_ok, orphans, report) = doctor(sb, host);
    assert_eq!(
        https_ok,
        !c.https_work() && c.files != Files::Corrupt,
        "{c:?}: {report}"
    );
    assert_eq!(orphans, usize::from(c.orphan()), "{c:?}: {report}");
    let dry = json(&doze(sb, host, &["dns-setup", "--dry-run", "--json"]));
    let data = &dry["data"];
    let what = data["what"].as_str().unwrap_or_default();
    let as_user = data["as_user"].as_str().unwrap_or_default();
    assert_eq!(
        data["nothing_to_do"], false,
        "{c:?}: the names are not set up in a sandbox"
    );
    assert_eq!(
        what.contains("trust the doze certificate authority"),
        c.https_work(),
        "{c:?}: {what}"
    );
    assert_eq!(
        as_user.contains("add-trusted-cert -d"),
        c.https_work(),
        "{c:?}: {dry}"
    );
    assert_eq!(
        what.contains("earlier doze certificate"),
        c.orphan(),
        "{c:?}: {what}"
    );
    if let Some(f) = other_fp {
        assert_eq!(
            dry.to_string().contains(f),
            c.orphan(),
            "{c:?}: another live root is never in a plan; a leftover only to remove it"
        );
    }
}

/// (b) the run reaches trusted, the leftover gone, one dialog per trust set or removed, one add only when needed.
fn run_reaches_trusted(c: Case, sb: &Sandbox, host: &FakeHost, other_fp: Option<&str>) {
    let ran = doze(sb, host, &["dns-setup"]);
    let store = fake::with(|s| s.clone()).unwrap();
    let (https_ok, orphans, report) = doctor(sb, host);
    assert_eq!(
        https_ok,
        c.files != Files::Corrupt,
        "{c:?}: {}\n{report}",
        ran.stderr
    );
    assert_eq!(orphans, 0, "{c:?}: {}\n{:?}", ran.stderr, store.ran);
    if let Some(f) = other_fp {
        let kept = store.trusted(f) && store.held().iter().any(|h| h == f);
        assert_eq!(kept, !c.orphan(), "{c:?}: {:?}", store.ran);
    }
    assert!(
        ran.stdout
            .contains("earlier doze certificates whose key is gone"),
        "{c:?}: the run says how each part came out:\n{}",
        ran.stdout
    );
    let needs_add = c.files == Files::None || (c.https_work() && !c.in_keychain);
    assert_eq!(store.adds, usize::from(needs_add), "{c:?}: {:?}", store.ran);
    let dialogs = usize::from(c.https_work()) + usize::from(c.orphan());
    assert_eq!(store.dialogs, dialogs, "{c:?}: {:?}", store.ran);
    // A trust that took is never called "still not in place".
    assert!(
        !ran.stderr.contains("https is still not in place"),
        "{c:?}: {}",
        ran.stderr
    );
}

fn one(c: Case) {
    let (sb, mut host, _) = setup::prepare(&["project pinned".to_owned()]);
    host.env.remove("DOZE_ZONE");
    let person = sb.root.join("person");
    host.person_home = Some(person.join(".doze"));
    let mut store = Store::default();
    let other_fp = other_root(c, &sb, &person, &mut store);
    let home = sb.home();
    this_root(c, &home, &mut store);
    let was = std::fs::read(ca_dir(&home).join("root.crt")).ok();
    fake::install(store);
    agree(c, &sb, &host, other_fp.as_deref());
    run_reaches_trusted(c, &sb, &host, other_fp.as_deref());
    // (c) nothing more for trust; (e) an authority made only when there was none.
    let again = json(&doze(&sb, &host, &["dns-setup", "--dry-run", "--json"]));
    let what = again["data"]["what"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(!what.contains("certificate"), "{c:?}: {what}");
    assert!(again["data"]["as_user"].is_null(), "{c:?}: {again}");
    let now = std::fs::read(ca_dir(&home).join("root.crt")).ok();
    if c.files == Files::None {
        assert!(now.is_some(), "{c:?}");
    } else {
        assert_eq!(now, was, "{c:?}: never remade");
    }
    fake::take();
}

/// With the list of homes unread nobody can say that a certificate is left over: it is said, and nothing is removed.
#[test]
fn nothing_is_forgotten_while_the_list_of_homes_cannot_be_read() {
    let c = Case {
        files: Files::Readable,
        in_keychain: true,
        trust: Trust::Admin,
        other: Other::Orphan,
    };
    let (sb, mut host, _) = setup::prepare(&["project pinned".to_owned()]);
    host.env.remove("DOZE_ZONE");
    let person = sb.root.join("person");
    host.person_home = Some(person.join(".doze"));
    let mut store = Store::default();
    let f = other_root(c, &sb, &person, &mut store).unwrap();
    this_root(c, &sb.home(), &mut store);
    fake::install(store);
    assert_eq!(doctor(&sb, &host).1, 1);
    let list = person.join(".doze/homes");
    std::fs::create_dir_all(&list).unwrap();
    let (_, orphans, report) = doctor(&sb, &host);
    let path = list.display().to_string();
    assert!(orphans == 0 && report.contains(&path), "{report}");
    let ran = doze(&sb, &host, &["trust", "--forget", &f]);
    assert!(
        ran.stderr.contains(&path) && ran.stderr.contains("nothing was removed"),
        "{}",
        ran.stderr
    );
    let ran = doze(&sb, &host, &["dns-setup"]);
    assert!(
        ran.stdout.contains("– skipped: earlier doze certificates") && ran.stdout.contains(&path),
        "{}\n{}",
        ran.stdout,
        ran.stderr
    );
    assert!(fake::with(|s| s.trusted(&f)).unwrap());
    fake::take();
}
