//! Blobs a whole-body `POST` is taking into the store, which garbage collection keeps.
//!
//! A monolithic upload (`POST /v2/<name>/blobs/uploads/?digest=`) streams its body straight into the blob store, then
//! takes the metadata lock and links the blob. Between the two the blob is in the store with no link, which is what a
//! collection removes. The upload holds its digest here from before it writes until it has linked, and a collection
//! keeps every digest held here. A collection holds this set's lock for its whole run, so an upload that starts during
//! one waits for it to end: either the collection ran before the blob was written, or it sees the digest.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use doze_oci::Digest;

/// The digests whole-body uploads are storing, each with how many uploads are storing it.
#[derive(Debug, Default)]
pub(crate) struct Storing {
    held: Mutex<BTreeMap<Digest, usize>>,
}

/// One upload's hold on its digest; dropping it lets the digest go.
#[derive(Debug)]
pub(crate) struct StoringGuard<'a> {
    set: &'a Storing,
    digest: Digest,
}

impl Storing {
    /// Holds `digest` until the guard is dropped. Waits while a collection runs.
    pub(crate) fn hold(&self, digest: &Digest) -> StoringGuard<'_> {
        *self.lock().entry(digest.clone()).or_default() += 1;
        StoringGuard {
            set: self,
            digest: digest.clone(),
        }
    }

    /// The set, locked: a collection holds this for its whole run and keeps every key.
    pub(crate) fn lock(&self) -> MutexGuard<'_, BTreeMap<Digest, usize>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for StoringGuard<'_> {
    fn drop(&mut self) {
        let mut held = self.set.lock();
        if let Some(n) = held.get_mut(&self.digest) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                held.remove(&self.digest);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Storing;
    use doze_oci::Digest;

    #[test]
    fn a_digest_is_held_while_any_upload_of_it_is_storing() {
        let set = Storing::default();
        let a = Digest::of(b"a");
        let b = Digest::of(b"b");
        let first = set.hold(&a);
        let second = set.hold(&a);
        let other = set.hold(&b);
        assert_eq!(set.lock().len(), 2);
        drop(first);
        assert!(
            set.lock().contains_key(&a),
            "another upload of it is still storing"
        );
        drop(second);
        assert!(!set.lock().contains_key(&a));
        drop(other);
        assert!(set.lock().is_empty());
    }
}
