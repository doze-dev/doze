//! More of Go's module gates, each against a signed registry on disk (audit F1, minors 3, 11, 12, 13).

use super::tests::{majors, modules, registry, viewdb};
use super::*;

/// Go's `TestEngineSupportGates`, fresh path: nothing runs the majors asked for, in Go's words (`EngineSupportError`).
#[test]
fn a_fresh_resolve_names_what_the_newest_release_supports() {
    let reg = registry(
        "supports",
        &[("0.2.0", 2, &["8"]), ("0.3.0", 2, &["9"])],
        "",
    );
    let err = modules(&reg)
        .resolve(&viewdb(), &majors(&["7"]), &mut Lock::default())
        .unwrap_err();
    assert_eq!(
        err,
        "no release of viewdb supports viewdb 7; latest (0.3.0) supports 9"
    );
}

/// Go's `TestUpgradeMovesPin`: a pin holds while a newer release appears; an upgrade moves it; a second changes
/// nothing.
#[test]
fn a_pin_holds_until_an_upgrade_and_a_second_upgrade_changes_nothing() {
    let first = registry("pinhold", &[("0.3.0", 2, &["9"])], "");
    let mut lock = Lock::default();
    modules(&first).resolve(&viewdb(), &[], &mut lock).unwrap();
    let reg = registry("pinhold", &[("0.3.0", 2, &["9"]), ("0.3.1", 2, &["9"])], "");
    let m = modules(&reg);
    let held = m.resolve(&viewdb(), &[], &mut lock).unwrap();
    assert_eq!(held.version, "0.3.0", "the pin wins over a newer release");
    let (from, r) = m.upgrade(&viewdb(), &[], &mut lock).unwrap();
    assert_eq!(
        (from.as_deref(), r.version.as_str()),
        (Some("0.3.0"), "0.3.1")
    );
    lock.dirty = false;
    let (from, r) = m.upgrade(&viewdb(), &[], &mut lock).unwrap();
    assert_eq!(
        (from.as_deref(), r.version.as_str()),
        (Some("0.3.1"), "0.3.1")
    );
    assert!(!lock.dirty, "nothing to write");
    drop(first);
}

/// Go's `TestRejectTamperedMetadata`: a release whose protocol, engines or checksum changed fails the index signature.
#[test]
fn a_release_changed_after_signing_is_refused() {
    let reg = registry("metadata", &[("0.3.0", 2, &["9"])], "");
    let m = modules(&reg);
    let index = reg.root.join("doze/viewdb/index.yaml");
    let signed = std::fs::read_to_string(&index).unwrap();
    let sha = signed
        .lines()
        .find_map(|l| l.trim().strip_prefix("sha256: "))
        .unwrap()
        .to_string();
    let changes = [
        ("protocol: 2", "protocol: 3".to_string()),
        ("- \"9\"", "- \"8\"".to_string()),
        (sha.as_str(), "0".repeat(64)),
    ];
    for (from, to) in changes {
        std::fs::write(&index, signed.replace(from, &to)).unwrap();
        let err = m.resolve(&viewdb(), &[], &mut Lock::default()).unwrap_err();
        assert!(
            err.starts_with("module index for doze/viewdb"),
            "{from}: {err}"
        );
    }
}

/// Go's `TestLockMissingFile`: a lock that is not there reads as an empty one.
#[test]
fn a_missing_lock_reads_as_empty() {
    let gone = std::env::temp_dir().join(format!(
        "doze-fetch-nolock-{}/doze.lock",
        std::process::id()
    ));
    let l = Lock::load(&gone).unwrap();
    assert!(l.modules.is_empty() && l.doze.is_empty() && !l.dirty);
}

/// Audit F1, minor 2: with the first registry down, a relative artifact address is fetched from the base that served
/// the index.
#[test]
fn a_relative_artifact_comes_from_the_base_that_answered() {
    let reg = registry("secondbase", &[("0.3.0", 2, &["9"])], "");
    let mut m = modules(&reg);
    m.registry
        .bases
        .insert(0, crate::registry::Base::Http("http://127.0.0.1:1".into()));
    let r = m.resolve(&viewdb(), &[], &mut Lock::default()).unwrap();
    assert_eq!(r.version, "0.3.0");
}

/// F1 audit 2, major 2: offline, an upgrade fails with the registry's error; it never reports a move from the cache.
#[test]
fn an_upgrade_needs_the_registry() {
    let reg = registry(
        "upgradeoff",
        &[("0.3.0", 2, &["9"]), ("0.3.1", 2, &["9"])],
        "",
    );
    let m = modules(&reg);
    m.fetch(&viewdb(), "0.3.1", None).unwrap();
    let mut lock = Lock::default();
    lock.modules.insert(
        "doze/viewdb".into(),
        Pin {
            version: "0.3.0".into(),
            protocol: 2,
            ..Pin::default()
        },
    );
    std::fs::remove_dir_all(&reg.root).unwrap();
    assert!(m.upgrade(&viewdb(), &[], &mut lock).is_err());
    assert_eq!(lock.modules["doze/viewdb"].version, "0.3.0");
    assert!(!lock.dirty);
}

/// F1 audit 2, major 1: a cold download that differs from the lock's pin is refused (`TestAChangedDownloadIsRefused`).
#[test]
fn a_cold_download_is_held_to_the_lock() {
    let reg = registry("coldpin", &[("0.3.0", 2, &["9"])], "");
    let err = modules(&reg)
        .fetch(&viewdb(), "0.3.0", Some("sha256:00"))
        .unwrap_err();
    assert!(
        err.starts_with("checksum mismatch") && err.contains("locked sha256:00"),
        "{err}"
    );
}

/// F1 audit 2, major 1: a pin with no `protocol:` (Go omitted it) is a Go-era pin, resolved again and replaced.
#[test]
fn a_pin_with_no_protocol_is_resolved_again() {
    let reg = registry("proto0", &[("0.2.1", 1, &["9"]), ("0.3.0", 2, &["9"])], "");
    let mut lock = Lock::default();
    lock.modules.insert(
        "doze/viewdb".into(),
        Pin {
            version: "0.2.1".into(),
            ..Pin::default()
        },
    );
    let r = modules(&reg).resolve(&viewdb(), &[], &mut lock).unwrap();
    assert_eq!(r.version, "0.3.0");
    assert_eq!(lock.modules["doze/viewdb"].protocol, 2);
}

/// F1 audit 2, major 1: a child that finds the build there once it holds the lock takes it as cached, never unpacking
/// over a build another child may be running.
#[test]
fn a_build_found_under_the_lock_is_not_unpacked_again() {
    let reg = registry("recheck", &[("0.3.0", 2, &["9"])], "");
    let m = modules(&reg);
    m.fetch(&viewdb(), "0.3.0", None).unwrap();
    let marker = m.content_dir(&viewdb(), "0.3.0").join("running");
    std::fs::write(&marker, b"x").unwrap();
    m.fetch(&viewdb(), "0.3.0", None).unwrap();
    assert!(marker.exists(), "the build was replaced");
}

/// What an older doze pinned for its engine builds names nothing here: it is passed over whatever it says, and a save
/// writes it back as it was.
#[test]
fn an_older_dozes_engine_pins_are_passed_over_and_kept() {
    let text = "engines:\n    recorddb:\n        \"16\":\n            resolved: ../x\n            source: mirror\n            hashes:\n                t1: sha256:aa\n";
    let lock = crate::lock::parse(text).unwrap();
    assert!(!lock.dirty);
    assert_eq!(crate::lock::render(&lock), text);
}
