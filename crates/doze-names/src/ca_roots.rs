//! The roots a doze home's certificate authority stands for, told from their certificates alone. Taking the trust in them
//! away needs no key, so an authority whose key is lost or broken, or that has expired, does not stay trusted for it.

use crate::ca::{ROOT_CRT, ROOT_KEY, ca_dir, previous_file, previous_unread, read_previous};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use x509_cert::Certificate;
use x509_cert::der::{DecodePem as _, Encode as _};

/// A home's roots: each one's certificate file and fingerprint (SHA-256, hex).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Roots {
    /// The root in use.
    pub current: Option<(PathBuf, String)>,
    /// The ones that were rotated out and are remembered; a file may be gone, or broken.
    pub previous: Vec<(PathBuf, String)>,
    /// The authority's folder, when there is an authority in it whose root cannot be told: its certificate is gone, cannot
    /// be read, or is none that doze made; or one it rotated out, whose certificate does not say what it is and the
    /// machine's store cannot be asked. Whether the machine trusts it cannot be said then.
    pub untold: Option<PathBuf>,
}

impl Roots {
    /// The roots of `home`.
    #[must_use]
    pub fn of(home: &Path) -> Roots {
        let dir = ca_dir(home);
        let (crt, key) = (dir.join(ROOT_CRT), dir.join(ROOT_KEY));
        let current = fingerprint(&crt).map(|fp| (crt.clone(), fp));
        let is_there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
        let (rotated, all_told) = rotated(&dir);
        Roots {
            untold: (current.is_none() && (is_there(&crt) || is_there(&key))
                || previous_unread(&dir)
                || !all_told)
                .then(|| dir.clone()),
            current,
            previous: rotated
                .into_iter()
                .map(|fp| (previous_file(&dir, &fp), fp))
                .collect(),
        }
    }

    /// Whether the machine trusts any of them.
    #[must_use]
    pub fn trusted(&self) -> bool {
        self.current
            .iter()
            .chain(&self.previous)
            .any(|(file, fp)| crate::trust_store::root_trusted(file, fp))
    }

    /// Every one's fingerprint.
    #[cfg(feature = "setup")]
    pub(crate) fn fingerprints(&self) -> Vec<String> {
        let all = self.current.iter().chain(&self.previous);
        all.map(|(_, fp)| fp.clone()).collect()
    }

    /// Every one's certificate file.
    #[cfg(feature = "setup")]
    pub(crate) fn files(&self) -> Vec<PathBuf> {
        self.current
            .iter()
            .chain(&self.previous)
            .map(|(file, _)| file.clone())
            .collect()
    }
}

/// The rotated-out roots that the authority in `dir` remembers and that are doze's by their certificate: the file that was
/// kept, or, where that is gone or does not show it, the one the machine's store holds. The list is a file of the person's own, so a fingerprint in
/// it alone says nothing: a root script that went by it could take away the trust in anybody's certificate.
#[must_use]
pub fn previous(dir: &Path) -> Vec<String> {
    rotated(dir).0
}

/// The same, and whether each one the authority remembers could be told to be one or not.
fn rotated(dir: &Path) -> (Vec<String>, bool) {
    let mut all_told = true;
    let mut all = read_previous(dir);
    all.retain(|fp| {
        let kept = fingerprint(&previous_file(dir, fp)).is_some_and(|of| of == *fp);
        kept || crate::trust_store::holds_doze_made(fp).unwrap_or_else(|| {
            all_told = false;
            false
        })
    });
    (all, all_told)
}

/// The fingerprint of the doze root certificate at `file`. Another program's certificate has none here, wherever it lies:
/// a script that stops trusting a root must never name one of those.
fn fingerprint(file: &Path) -> Option<String> {
    let pem = std::fs::read(file).ok()?;
    let cert = Certificate::from_pem(&pem).ok()?;
    if !crate::trust_store::doze_made(&cert) {
        return None;
    }
    Some(hex::encode(Sha256::digest(cert.to_der().ok()?)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::ca::Ca;

    /// The authority's two files, each as it should be, broken or gone.
    #[test]
    fn the_certificate_alone_says_which_root_it_is() {
        let home = crate::registry::tests::home();
        let dir = ca_dir(&home);
        assert_eq!(Roots::of(&home), Roots::default(), "no authority, no doubt");
        let ca = Ca::load_or_create(&dir).unwrap();
        let (crt, key) = (dir.join(ROOT_CRT), dir.join(ROOT_KEY));
        let good = std::fs::read(&crt).unwrap();
        for key_is in [Some("garbage"), None] {
            match key_is {
                Some(text) => std::fs::write(&key, text).unwrap(),
                None => std::fs::remove_file(&key).unwrap(),
            }
            let roots = Roots::of(&home);
            assert_eq!(roots.current, Some((crt.clone(), ca.fingerprint())));
            assert_eq!(roots.untold, None, "{key_is:?}");
        }
        std::fs::write(&crt, "garbage").unwrap();
        assert_eq!(Roots::of(&home).untold, Some(dir.clone()));
        std::fs::remove_file(&crt).unwrap();
        assert_eq!(Roots::of(&home), Roots::default());
        std::fs::write(&key, "a key").unwrap();
        assert_eq!(Roots::of(&home).untold, Some(dir.clone()));
        std::fs::write(&crt, good).unwrap();
        assert_eq!(Roots::of(&home).untold, None);
        std::fs::remove_dir_all(&home).unwrap();
    }

    /// A fingerprint that the list names and no doze certificate has is nobody's to untrust.
    #[test]
    fn a_fingerprint_without_a_doze_certificate_is_none_of_them() {
        let home = crate::registry::tests::home();
        let dir = ca_dir(&home);
        let old = Ca::load_or_create(&dir).unwrap().fingerprint();
        Ca::rotate(&dir).unwrap();
        let theirs = "ab".repeat(32);
        let list = serde_json::to_string(&[&old, &theirs]).unwrap();
        std::fs::write(dir.join("previous.json"), list).unwrap();
        crate::trust_store::fake::install(crate::trust_store::fake::Store::default());
        assert_eq!(previous(&dir), std::slice::from_ref(&old), "no file of it");
        std::fs::write(previous_file(&dir, &theirs), "another's").unwrap();
        assert_eq!(previous(&dir), std::slice::from_ref(&old));
        // Doze's own certificate under another's name does not lend it.
        std::fs::copy(previous_file(&dir, &old), previous_file(&dir, &theirs)).unwrap();
        assert_eq!(previous(&dir), [old]);
        crate::trust_store::fake::take();
        // A list that does not read may name one that is still trusted.
        std::fs::write(dir.join("previous.json"), "garbage").unwrap();
        assert_eq!(Roots::of(&home).untold, Some(dir));
        std::fs::remove_dir_all(&home).unwrap();
    }

    /// The file that was kept of a rotated-out root is broken: the store says whether it still holds that root, and where it
    /// cannot say either, nobody can.
    #[test]
    fn a_broken_file_of_a_rotated_root_is_asked_of_the_store() {
        use crate::trust_store::fake::{Store, install, take};
        let home = crate::registry::tests::home();
        let dir = ca_dir(&home);
        let fp = Ca::load_or_create(&dir).unwrap().fingerprint();
        let pem = std::fs::read_to_string(dir.join(ROOT_CRT)).unwrap();
        Ca::rotate(&dir).unwrap();
        let file = previous_file(&dir, &fp);
        for broken in [Some("garbage"), None] {
            match broken {
                Some(text) => std::fs::write(&file, text).unwrap(),
                None => std::fs::remove_file(&file).unwrap(),
            }
            install(Store {
                certs: vec![pem.clone()],
                admin: [fp.clone()].into(),
                ..Store::default()
            });
            let roots = Roots::of(&home);
            assert_eq!(roots.previous, [(file.clone(), fp.clone())], "{broken:?}");
            assert_eq!(roots.untold, None);
            assert!(roots.trusted(), "{broken:?}: it still is");
            install(Store::default());
            assert_eq!(Roots::of(&home).previous, [], "it is off this computer");
            install(Store {
                silent: true,
                ..Store::default()
            });
            assert_eq!(Roots::of(&home).untold, Some(dir.clone()), "{broken:?}");
        }
        take();
        std::fs::remove_dir_all(&home).unwrap();
    }

    /// A rotated-out root is told too.
    #[test]
    fn a_root_that_was_rotated_out_is_one_of_them() {
        let home = crate::registry::tests::home();
        let dir = ca_dir(&home);
        let old = Ca::load_or_create(&dir).unwrap().fingerprint();
        let new = Ca::rotate(&dir).unwrap().fingerprint();
        let roots = Roots::of(&home);
        assert_eq!(roots.current.unwrap().1, new);
        assert_eq!(roots.previous.first().unwrap().1, old);
        std::fs::remove_dir_all(&home).unwrap();
    }
}
