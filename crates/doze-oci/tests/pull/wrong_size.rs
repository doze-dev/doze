//! A manifest that gives a layer the wrong size: the pull fails, and the store keeps what it held.

use doze_oci::{Digest, Puller};

use crate::fake::{OCI_INDEX, OCI_MANIFEST, arm, image, reference, registry, store};

/// A layer another image already brought, named again by a manifest that says it is larger than it is. The registry
/// serves the true bytes. The pull is refused; the blob, which is what its digest says, is not removed from under
/// the image that has it. It used to be.
#[test]
fn a_wrong_size_in_a_manifest_does_not_remove_a_blob_the_store_already_had() {
    let mut image = image();
    let shared = Digest::of(&image.layers[0]);
    let size = image.layers[0].len();
    let manifest = String::from_utf8(image.manifest.clone()).unwrap();
    let wrong = manifest.replace(
        &format!("\"size\":{size}}}"),
        &format!("\"size\":{}}}", size + 7),
    );
    assert_ne!(wrong, manifest);
    image.manifest = wrong.into_bytes();
    image.index = format!(
        r#"{{"schemaVersion":2,"mediaType":"{OCI_INDEX}","manifests":[{{"mediaType":"{OCI_MANIFEST}","digest":"{}","size":{},"platform":{{"architecture":"arm64","os":"linux"}}}}]}}"#,
        Digest::of(&image.manifest),
        image.manifest.len()
    )
    .into_bytes();
    for parallel in [false, true] {
        let mut fake = registry(&image);
        fake.open = true;
        let store = store();
        store.put(&image.layers[0]).unwrap();
        let name = reference("reg.example/team/app:1.0");
        let pulled = if parallel {
            let shared_fake = crate::parallel::Shared(std::sync::Mutex::new(fake));
            Puller::new(&shared_fake, &store).pull_parallel(&name, &arm(), 2, &mut |_| {})
        } else {
            Puller::new(&fake, &store).pull(&name, &arm(), &mut |_| {})
        };
        let said = pulled.unwrap_err().to_string();
        assert!(said.contains("its manifest says"), "{said}");
        assert_eq!(
            store.size(&shared).unwrap(),
            Some(size as u64),
            "the blob another image has was removed (parallel: {parallel})"
        );
        assert!(store.verify(&shared).unwrap());
    }
}
