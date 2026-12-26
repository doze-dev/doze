//! The state table of `doze trust --forget`, against a stand-in keychain (`trust_store::fake`), never the real one: the
//! certificate in use is kept, a stale one removed (admin- or user-trusted), none stale is nothing to do, several stale
//! go together or one by one, and a certificate that only borrows doze's name is refused. Every removal is idempotent:
//! planned again, there is nothing left.

use super::*;
use crate::ca::{Ca, ca_dir};
use crate::trust_store::fake::{self, Store};
use crate::trust_store::{lookalike_roots, orphaned_roots};
use x509_cert::der::{Decode, EncodePem};

/// A folder of its own under the system's temporary one, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d =
            std::env::temp_dir().join(format!("doze-names-forget-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pem(home: &Path) -> String {
    std::fs::read_to_string(ca_dir(home).join("root.crt")).unwrap()
}

fn fp(pem: &str) -> String {
    crate::trust_store::pem_fingerprint(pem).unwrap()
}

/// A root made in `home`, put in the keychain and trusted (admin, or the person's own domain); its home removed when
/// `gone`, so its key is gone with it.
fn root(home: &Path, store: &mut Store, admin: bool, gone: bool) -> String {
    Ca::load_or_create(&ca_dir(home)).unwrap();
    let p = pem(home);
    let f = fp(&p);
    store.certs.push(p);
    if admin {
        store.admin.insert(f.clone());
    } else {
        store.user.insert(f.clone());
    }
    if gone {
        std::fs::remove_dir_all(home).unwrap();
    }
    f
}

/// A certificate named like doze's that doze did not make: a leaf (no authority, not self-issued), trusted.
fn lookalike(dir: &Path, store: &mut Store) -> String {
    let ca = Ca::load_or_create(&ca_dir(&dir.join("issuer"))).unwrap();
    let leaf = ca
        .mint("doze local CA lookalike", &dir.join("leaf"), true)
        .unwrap();
    let cert = x509_cert::Certificate::from_der(&leaf.cert_der).unwrap();
    let p = cert.to_pem(p256::pkcs8::LineEnding::LF).unwrap();
    let f = fp(&p);
    store.certs.push(p);
    store.admin.insert(f.clone());
    f
}

/// Plans the removal of `chosen` for `home`, writes the files, applies the plan to the stand-in, cleans up.
fn run(home: &Path, chosen: &[Orphan]) {
    let p = plan(Os::Mac, home, chosen).unwrap();
    write_files(home, chosen).unwrap();
    for part in [&p.as_user_before, &p.script, &p.as_user] {
        fake::with(|s| s.apply(part)).unwrap().unwrap();
    }
    remove_files(home);
    assert!(!files_dir(home).exists());
}

fn gone_from(s: &Store, f: &str) -> bool {
    !s.trusted(f) && !s.held().iter().any(|h| h == f)
}

#[test]
fn the_certificate_in_use_is_kept_and_a_stale_one_removed_once() {
    for admin in [true, false] {
        let dir = Scratch::new("1");
        let home = dir.path().join("home");
        let mut store = Store::default();
        let stale = root(&dir.path().join("gone"), &mut store, admin, true);
        let current = root(&home, &mut store, true, false);
        fake::install(store);
        let live = crate::ca::home_fingerprints(&home).unwrap();
        let orphans = orphaned_roots(&live);
        assert_eq!(orphans.len(), 1, "admin {admin}");
        assert!(orphans[0].common_name.starts_with("doze local CA"));
        assert!(orphans[0].valid_from.ends_with(" UTC"));
        assert_eq!(choose(&current, &orphans, &live, &[]), Chosen::InUse);
        assert_eq!(choose(&current[..12], &orphans, &live, &[]), Chosen::InUse);
        let Chosen::These(chosen) = choose(&stale[..12], &orphans, &live, &[]) else {
            panic!("the stale root by its prefix");
        };
        let p = plan(Os::Mac, &home, &chosen).unwrap();
        let all = format!("{}\n{}\n{}", p.as_user_before, p.script, p.as_user);
        assert!(all.contains(&stale) && !all.contains(&current), "{all}");
        assert!(p.what.contains("earlier doze certificate"), "{}", p.what);
        run(&home, &chosen);
        let s = fake::with(|s| s.clone()).unwrap();
        assert!(gone_from(&s, &stale), "admin {admin}: {:?}", s.ran);
        assert!(s.trusted(&current) && s.held().contains(&current));
        // The admin setting is asked about first; a root the person trusted in their own domain only is asked about in
        // that one too (macOS may say "not found" for the first without a dialog; the stand-in counts it).
        assert_eq!(s.dialogs, if admin { 1 } else { 2 }, "{:?}", s.ran);
        // Idempotent: nothing is left to name.
        let again = orphaned_roots(&live);
        assert!(again.is_empty());
        assert_eq!(choose(&stale, &again, &live, &[]), Chosen::Gone);
        assert!(plan(Os::Mac, &home, &again).is_none());
        fake::take();
    }
}

#[test]
fn none_stale_is_nothing_to_do() {
    let dir = Scratch::new("2");
    let home = dir.path().join("home");
    let mut store = Store::default();
    let current = root(&home, &mut store, true, false);
    fake::install(store);
    let live = crate::ca::home_fingerprints(&home).unwrap();
    let orphans = orphaned_roots(&live);
    assert!(orphans.is_empty());
    assert!(plan(Os::Mac, &home, &orphans).is_none());
    assert_eq!(choose(&"ab".repeat(32), &orphans, &live, &[]), Chosen::Gone);
    assert_eq!(choose(&current, &orphans, &live, &[]), Chosen::InUse);
    assert_eq!(
        choose("7c27", &orphans, &live, &[]),
        Chosen::NotAFingerprint
    );
    assert_eq!(
        choose("not hex!", &orphans, &live, &[]),
        Chosen::NotAFingerprint
    );
    fake::take();
}

#[test]
fn several_stale_go_together_and_a_shared_prefix_is_refused() {
    let dir = Scratch::new("3");
    let home = dir.path().join("home");
    let mut store = Store::default();
    let a = root(&dir.path().join("a"), &mut store, true, true);
    let b = root(&dir.path().join("b"), &mut store, false, true);
    let current = root(&home, &mut store, true, false);
    fake::install(store);
    let live = crate::ca::home_fingerprints(&home).unwrap();
    let orphans = orphaned_roots(&live);
    assert_eq!(orphans.len(), 2);
    // The same leftovers under a prefix both share: refused, never a guess.
    let mut twins = orphans.clone();
    for (o, f) in twins.iter_mut().zip(["aaaaaaaa11", "aaaaaaaa22"]) {
        o.fingerprint = format!("{f}{}", &o.fingerprint[10..]);
    }
    assert_eq!(choose("aaaaaaaa", &twins, &live, &[]), Chosen::Ambiguous(2));
    let p = plan(Os::Mac, &home, &orphans).unwrap();
    assert!(
        p.what.starts_with("remove 2 earlier doze certificates"),
        "{}",
        p.what
    );
    run(&home, &orphans);
    let s = fake::with(|s| s.clone()).unwrap();
    assert!(gone_from(&s, &a) && gone_from(&s, &b), "{:?}", s.ran);
    assert!(s.trusted(&current));
    assert!(orphaned_roots(&live).is_empty());
    fake::take();
}

#[test]
fn a_certificate_doze_did_not_make_is_refused_and_never_offered() {
    let dir = Scratch::new("4");
    let home = dir.path().join("home");
    let mut store = Store::default();
    root(&home, &mut store, true, false);
    let other = lookalike(dir.path(), &mut store);
    fake::install(store);
    let live = crate::ca::home_fingerprints(&home).unwrap();
    let orphans = orphaned_roots(&live);
    assert!(orphans.is_empty(), "{orphans:?}");
    let look = lookalike_roots();
    assert_eq!(look, vec![other.clone()]);
    assert_eq!(choose(&other, &orphans, &live, &look), Chosen::NotDoze);
    fake::take();
}

#[test]
fn other_systems_plan_nothing() {
    let dir = Scratch::new("5");
    let o = Orphan {
        fingerprint: "ab".repeat(32),
        common_name: "doze local CA · x · 2026-11-28".into(),
        valid_from: "2026-11-28 08:00 UTC".into(),
        pem: String::new(),
    };
    for os in [Os::Linux, Os::Windows, Os::Other] {
        assert!(plan(os, dir.path(), std::slice::from_ref(&o)).is_none());
    }
    assert!(plan(Os::Mac, dir.path(), &[]).is_none());
}
