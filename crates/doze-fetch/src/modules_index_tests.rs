//! Which index is believed: one sealed as a whole with the registry key, and no older than one this machine has seen
//! at that address. What a host can do with what it serves, and what goes on working while it does.

use super::tests::{DAY, modules, publish, registry, seal, viewdb};
use super::*;
use crate::registry::{Base, DEFAULT_BASE, PAGES_BASE};
use std::path::Path;

const V3: &[(&str, i64, &[&str])] = &[("0.3.0", 2, &["9"])];
const V31: &[(&str, i64, &[&str])] = &[("0.3.0", 2, &["9"]), ("0.3.1", 2, &["9"])];

fn index_file(root: &Path) -> PathBuf {
    root.join("doze/viewdb/index.yaml")
}

fn read(root: &Path) -> String {
    std::fs::read_to_string(index_file(root)).unwrap()
}

fn resolve(m: &Modules) -> Result<Resolved, String> {
    m.resolve(&viewdb(), &[], &mut Lock::default())
}

/// The oldest doze a release needs decides who takes it, so a host may not raise it (to hide the release) or lower it.
#[test]
fn a_changed_doze_field_is_refused() {
    let reg = registry("dozefield", V3, "");
    let m = modules(&reg);
    let served = read(&reg.root);
    for doze in ["9.9.9", "0.1.0"] {
        std::fs::write(
            index_file(&reg.root),
            served.replace("doze: 0.3.0", &format!("doze: {doze}")),
        )
        .unwrap();
        let err = resolve(&m).unwrap_err();
        assert!(
            err.contains("does not match the registry key"),
            "{doze}: {err}"
        );
    }
}

/// Leaving the seal out is no way round it, and a person with an old copy of the registry reads what to do.
#[test]
fn an_index_without_a_seal_is_refused() {
    let reg = registry("noseal", V3, "");
    let m = modules(&reg);
    let served = read(&reg.root);
    let (without, _) = served.split_once("seal: ").unwrap();
    std::fs::write(index_file(&reg.root), without).unwrap();
    let err = resolve(&m).unwrap_err();
    assert!(
        err.contains("it has no seal") && err.contains("copy the registry there again"),
        "{err}"
    );
    // Something written after the seal is not under it.
    std::fs::write(index_file(&reg.root), format!("{served}serial: 7\n")).unwrap();
    assert!(resolve(&m).unwrap_err().contains("it has no seal"));
}

/// aws's index has as good a seal as kafka's: served in its place, it would have aws run as kafka.
#[test]
fn another_modules_index_is_refused() {
    let reg = registry("another", V3, "");
    let served = read(&reg.root);
    let (text, _) = served.split_once("seal: ").unwrap();
    for (from, to, says) in [
        ("module: viewdb", "module: recorddb", "doze/recorddb"),
        ("namespace: doze", "namespace: other", "other/viewdb"),
    ] {
        let other = text.replacen(from, to, 1);
        assert_ne!(other, text);
        std::fs::write(index_file(&reg.root), seal(&other)).unwrap();
        let err = resolve(&modules(&reg)).unwrap_err();
        assert!(err.contains(&format!("it is the index of {says}")), "{err}");
    }
}

/// What to do depends on whose the address is: the keeper of a copy can make it again, and for the registry's own
/// there is nothing to do but to say so. Either way the file that remembers is named.
#[test]
fn a_copy_of_the_registry_is_told_to_be_made_again() {
    for own in [DEFAULT_BASE, PAGES_BASE, "https://registry.doze-dev.com/"] {
        assert!(Base::Http(own.into()).official(), "{own}");
    }
    let reg = registry("mirror", V3, "");
    let mut m = modules(&reg);
    let old = read(&reg.root);
    let (unsealed, _) = old.split_once("seal: ").unwrap();
    let serve = |text: &str| Base::Http(host(text.as_bytes().to_vec(), 0));
    m.registry.bases = vec![serve(unsealed)];
    let err = resolve(&m).unwrap_err();
    assert!(
        err.contains("it has no seal") && err.contains("copy the registry there again"),
        "{err}"
    );
    let base = serve(&old);
    crate::registry::seen::Seen::new(&reg.home).newer(&base.address(), "doze/viewdb", DAY + 9);
    m.registry.bases = vec![base];
    let err = resolve(&m).unwrap_err();
    assert!(
        err.contains("copy the registry there again, or delete its line in")
            && err.contains("registry-seen"),
        "{err}"
    );
}

/// With no build here there is nothing to run but what the registry has, so its answer is waited for; with one, a slow
/// registry does not hold it up.
#[test]
fn a_slow_registry_is_waited_for_when_there_is_no_build_here() {
    let reg = registry("slow", V3, "");
    let mut m = modules(&reg);
    m.registry.budget = std::time::Duration::from_millis(300);
    let index = read(&reg.root).into_bytes();
    let slow = |m: &mut Modules| m.registry.bases = vec![Base::Http(host(index.clone(), 900))];
    slow(&mut m);
    // The index came; its archive is relative to a host that has none, which is as far as this goes.
    let err = resolve(&m).unwrap_err();
    assert!(!err.contains("fetching module index"), "{err}");
    m.registry.bases = vec![Base::Dir(reg.root.clone())];
    resolve(&m).unwrap();
    slow(&mut m);
    let r = resolve(&m).unwrap();
    assert!(
        r.notes[0].contains("no answer within 0.3s"),
        "{:?}",
        r.notes
    );
    slow(&mut m);
    m.upgrade(&viewdb(), &[], &mut Lock::default()).unwrap();
}

/// A host that answers one request with `body`, after so many milliseconds; its address.
fn host(body: Vec<u8>, after: u64) -> String {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut c, _) = l.accept().unwrap();
        let _ = c.read(&mut [0u8; 2048]);
        std::thread::sleep(std::time::Duration::from_millis(after));
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        let _ = c.write_all(head.as_bytes());
        let _ = c.write_all(&body);
    });
    at
}

/// A sealed index with no serial could be served for ever: the registry makes none, so it is refused.
#[test]
fn a_sealed_index_without_a_serial_is_refused() {
    let reg = registry("noserial", V3, "");
    let served = read(&reg.root);
    let (text, _) = served.split_once("serial: ").unwrap();
    std::fs::write(index_file(&reg.root), seal(text)).unwrap();
    let err = resolve(&modules(&reg)).unwrap_err();
    assert!(err.contains("serial"), "{err}");
    std::fs::write(
        index_file(&reg.root),
        seal(&format!("{text}serial: {}\n", i64::MAX)),
    )
    .unwrap();
    let err = resolve(&modules(&reg)).unwrap_err();
    assert!(err.contains("serial"), "{err}");
}

#[test]
fn an_index_older_than_one_seen_is_refused() {
    let reg = registry("replay", V3, "");
    let m = modules(&reg);
    let old = read(&reg.root);
    publish(&reg, V31, "", 5);
    assert_eq!(resolve(&m).unwrap().version, "0.3.1");
    std::fs::write(index_file(&reg.root), old).unwrap();
    let err = resolve(&m).unwrap_err();
    for says in [
        "older than one this machine has seen",
        &format!("serial {},", DAY + 1),
        &format!("seen {}", DAY + 5),
        "newer versions may be missing from it",
        "registry-seen",
    ] {
        assert!(err.contains(says), "{says}: {err}");
    }
    assert!(m.upgrade(&viewdb(), &[], &mut Lock::default()).is_err());
    assert!(m.index(&viewdb()).is_err());
    // The registry publishes again above what was seen: that is the way out.
    publish(&reg, V31, "", 6);
    assert_eq!(resolve(&m).unwrap().version, "0.3.1");
}

/// A lock names the version and its checksum, so an older index has nothing left to decide: neither a build that is
/// here (nothing is asked) nor one that has to be downloaded again is held up by it.
#[test]
fn a_lock_goes_on_working_while_an_older_index_is_served() {
    let reg = registry("replaypin", V3, "");
    let m = modules(&reg);
    let old = read(&reg.root);
    let mut lock = Lock::default();
    m.resolve(&viewdb(), &[], &mut lock).unwrap();
    publish(&reg, V31, "", 5);
    m.index(&viewdb()).unwrap();
    std::fs::write(index_file(&reg.root), &old).unwrap();
    m.resolve(&viewdb(), &[], &mut lock).unwrap();
    std::fs::remove_dir_all(reg.home.join("modules")).unwrap();
    let again = m.resolve(&viewdb(), &[], &mut lock).unwrap();
    assert_eq!(again.version, "0.3.0");
    // Pinned to a version the older index lacks: that is why, and not "no longer published".
    let pin = lock.modules.get_mut("doze/viewdb").unwrap();
    pin.version = "0.3.1".into();
    pin.hashes.clear();
    let err = m.resolve(&viewdb(), &[], &mut lock).unwrap_err();
    assert!(
        err.contains("older than one this machine has seen"),
        "{err}"
    );
}

/// Each address has a memory of its own: another copy of the registry may be behind.
#[test]
fn another_address_is_not_held_to_what_this_one_served() {
    let reg = registry("twoaddresses", V3, "");
    let mut m = modules(&reg);
    let mirror = reg.root.with_file_name("mirror");
    std::fs::create_dir_all(mirror.join("doze/viewdb")).unwrap();
    std::fs::copy(index_file(&reg.root), index_file(&mirror)).unwrap();
    publish(&reg, V31, "", 5);
    m.index(&viewdb()).unwrap();
    m.registry.bases = vec![crate::registry::Base::Dir(mirror)];
    assert!(m.index(&viewdb()).unwrap().releases.contains_key("0.3.0"));
}

/// A refused index is not a registry that cannot be reached: the build that happens to be here is not run in its place.
#[test]
fn a_refused_index_is_not_passed_over_for_the_cache() {
    let reg = registry("nofallback", V3, "");
    let m = modules(&reg);
    resolve(&m).unwrap();
    let changed = read(&reg.root).replace("stable: 0.3.0", "stable: 0.2.0");
    std::fs::write(index_file(&reg.root), changed).unwrap();
    assert!(resolve(&m).is_err());
    std::fs::remove_dir_all(&reg.root).unwrap();
    assert_eq!(resolve(&m).unwrap().version, "0.3.0");
}

/// A home that came back from a backup has forgotten the newest: it takes what is served, and remembers again.
#[test]
fn a_home_from_a_backup_remembers_again() {
    let reg = registry("backup", V3, "");
    let m = modules(&reg);
    let old = read(&reg.root);
    m.index(&viewdb()).unwrap();
    let seen = reg.home.join("registry-seen");
    let backup = std::fs::read(&seen).unwrap();
    publish(&reg, V31, "", 5);
    m.index(&viewdb()).unwrap();
    std::fs::write(&seen, backup).unwrap();
    let new = read(&reg.root);
    std::fs::write(index_file(&reg.root), &old).unwrap();
    m.index(&viewdb()).unwrap();
    std::fs::write(index_file(&reg.root), new).unwrap();
    m.index(&viewdb()).unwrap();
    std::fs::write(index_file(&reg.root), old).unwrap();
    assert!(m.index(&viewdb()).is_err());
}
