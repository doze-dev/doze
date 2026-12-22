//! Pulls against a registry that lives in memory and behaves as real ones do: tokens, redirects to a storage host,
//! and now and then the wrong bytes.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

mod auth;
mod fake;
mod parallel;
mod stopping;
mod wrong_size;

use doze_oci::{Digest, Error, Progress, Puller};
use fake::{OCI_INDEX, arm, image, reference, registry, store, urls};

#[test]
fn a_pull_brings_everything_and_checks_it() {
    let image = image();
    let fake = registry(&image);
    let store = store();
    let mut events = Vec::new();
    let pulled = Puller::new(&fake, &store)
        .pull(&reference("reg.example/team/app:1.0"), &arm(), &mut |p| {
            events.push(p)
        })
        .unwrap();
    assert_eq!(pulled.top, Digest::of(&image.index));
    assert_eq!(pulled.manifest_digest, Digest::of(&image.manifest));
    assert_eq!(pulled.config.config.cmd.unwrap(), ["/app"]);
    for blob in [
        &image.index,
        &image.manifest,
        &image.config,
        &image.layers[0],
        &image.layers[1],
    ] {
        assert!(store.verify(&Digest::of(blob)).unwrap());
    }
    assert_eq!(store.list().unwrap().len(), 5);
    assert_eq!(
        events[0],
        Progress::Resolved {
            layers: 2,
            bytes: (image.config.len() + image.layers[0].len() + image.layers[1].len()) as u64
        }
    );
    assert!(
        matches!(events[1], Progress::Fetching(..)) && matches!(events[2], Progress::Fetched(_))
    );
    // one challenge, one token, and then the token is reused for every other request
    let log = urls(&fake);
    assert_eq!(log.iter().filter(|u| u.contains("auth.example")).count(), 1);
    assert_eq!(
        log.len(),
        1 + 1 + 1 + 1 + 1 + 2,
        "manifest (401), token, manifest, child manifest, config, two layers: {log:?}"
    );
    assert_eq!(
        log[1],
        "https://auth.example/token?service=reg.example&scope=repository%3Ateam%2Fapp%3Apull"
    );
}

#[test]
fn a_second_pull_fetches_no_layers() {
    let image = image();
    let fake = registry(&image);
    let store = store();
    let mut puller = Puller::new(&fake, &store);
    puller
        .pull(&reference("reg.example/team/app:1.0"), &arm(), &mut |_| {})
        .unwrap();
    let before = fake.log.borrow().len();
    let mut events = Vec::new();
    puller
        .pull(&reference("reg.example/team/app:1.0"), &arm(), &mut |p| {
            events.push(p)
        })
        .unwrap();
    let after: Vec<String> = urls(&fake).split_off(before);
    assert!(
        after.iter().all(|u| u.starts_with("/manifests/")),
        "{after:?}"
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Progress::Cached(_)))
            .count(),
        2
    );
}

#[test]
fn a_pull_by_digest_must_get_that_digest() {
    let image = image();
    let mut fake = registry(&image);
    fake.open = true;
    let store = store();
    let pinned = format!("reg.example/team/app@{}", Digest::of(&image.index));
    assert!(
        Puller::new(&fake, &store)
            .pull(&reference(&pinned), &arm(), &mut |_| {})
            .is_ok()
    );

    let other = Digest::of(b"something else");
    let lie = format!("https://reg.example/v2/team/app/manifests/{other}");
    fake.pages
        .insert(lie, (OCI_INDEX.into(), image.index.clone()));
    let got = Puller::new(&fake, &store).pull(
        &reference(&format!("reg.example/team/app@{other}")),
        &arm(),
        &mut |_| {},
    );
    assert!(matches!(got, Err(Error::DigestMismatch { .. })));
}

#[test]
fn wrong_bytes_are_refused_and_not_kept() {
    let image = image();
    let base = "https://reg.example/v2/team/app";
    for victim in ["layer", "config", "manifest"] {
        let mut fake = registry(&image);
        fake.open = true;
        let key = match victim {
            "layer" => format!("{base}/blobs/{}", Digest::of(&image.layers[1])),
            "config" => format!("{base}/blobs/{}", Digest::of(&image.config)),
            _ => format!("{base}/manifests/{}", Digest::of(&image.manifest)),
        };
        fake.pages.get_mut(&key).unwrap().1[10] ^= 1;
        let store = store();
        let got = Puller::new(&fake, &store).pull(
            &reference("reg.example/team/app:1.0"),
            &arm(),
            &mut |_| {},
        );
        assert!(
            matches!(got, Err(Error::DigestMismatch { .. })),
            "{victim}: {got:?}"
        );
        for (digest, _) in store.list().unwrap() {
            assert!(
                store.verify(&digest).unwrap(),
                "{victim}: a blob that is not what its name says"
            );
        }
    }
}

#[test]
fn a_layer_longer_than_its_manifest_says_is_cut_off() {
    let image = image();
    let mut fake = registry(&image);
    fake.open = true;
    let key = format!(
        "https://reg.example/v2/team/app/blobs/{}",
        Digest::of(&image.layers[0])
    );
    fake.pages
        .get_mut(&key)
        .unwrap()
        .1
        .extend_from_slice(&[0; 1_000_000]);
    let store = store();
    let got = Puller::new(&fake, &store).pull(
        &reference("reg.example/team/app:1.0"),
        &arm(),
        &mut |_| {},
    );
    assert!(matches!(got, Err(Error::TooLarge { .. })), "{got:?}");
}

#[test]
fn blobs_redirected_to_storage_never_carry_the_token() {
    let image = image();
    let mut fake = registry(&image);
    fake.redirect_blobs = true;
    let store = store();
    Puller::new(&fake, &store)
        .pull(&reference("reg.example/team/app:1.0"), &arm(), &mut |_| {})
        .unwrap();
    assert_eq!(
        fake.log
            .borrow()
            .iter()
            .filter(|r| r.url.starts_with("https://cdn.example"))
            .count(),
        3
    );
    assert_eq!(store.list().unwrap().len(), 5);
}

#[test]
fn endless_redirects_end() {
    let image = image();
    let mut fake = registry(&image);
    (fake.open, fake.loop_redirects) = (true, true);
    let got = Puller::new(&fake, &store()).pull(
        &reference("reg.example/team/app:1.0"),
        &arm(),
        &mut |_| {},
    );
    assert!(matches!(got, Err(Error::Transport(_))));
    assert!(fake.log.borrow().len() <= 6);
}

#[test]
fn no_image_for_the_platform_says_what_there_is() {
    let image = image();
    let fake = registry(&image);
    let got = Puller::new(&fake, &store()).pull(
        &reference("reg.example/team/app:1.0"),
        &"linux/amd64".parse().unwrap(),
        &mut |_| {},
    );
    let Err(Error::NoPlatform { wanted, available }) = got else {
        panic!("{got:?}")
    };
    assert_eq!(
        (wanted.as_str(), available.as_str()),
        ("linux/amd64", "linux/arm64")
    );
}

#[test]
fn the_registrys_own_words_reach_the_user() {
    let image = image();
    let fake = registry(&image);
    let got = Puller::new(&fake, &store()).pull(
        &reference("reg.example/team/app:nope"),
        &arm(),
        &mut |_| {},
    );
    let Err(Error::Registry {
        status,
        code,
        message,
    }) = got
    else {
        panic!("{got:?}")
    };
    assert_eq!(
        (status, code.as_str(), message.as_str()),
        (404, "MANIFEST_UNKNOWN", "manifest unknown")
    );
}
