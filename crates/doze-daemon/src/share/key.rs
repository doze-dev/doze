//! Which container an image is, on the record: found, or made under a key of its own.

use super::store::{Shared, Users};
use doze_config::shared_image::SharedImage;
use sha2::{Digest, Sha256};

/// A key is the first label of its container's name, and with a word after it still one: `postgres-18`,
/// `postgres-18-3f9a1c`.
const LONGEST: usize = 63;
const MARK: usize = 6;

/// The key of `image`'s container, if it is on the record.
pub(super) fn find(users: &Users, image: &SharedImage) -> Option<String> {
    let image = image.to_string();
    let found = users.iter().find(|(_, s)| s.image == image);
    found.map(|(key, _)| key.clone())
}

/// The key of `image`'s container, which is on the record from now on.
pub(super) fn enter(users: &mut Users, image: &SharedImage) -> String {
    if let Some(key) = find(users, image) {
        return key;
    }
    let mut key = plain(image, LONGEST);
    // Another image has it: one of the same name on another registry, or one whose tag comes to the same letters.
    if users.contains_key(&key) {
        let mark = hex::encode(Sha256::digest(image.reference().to_string()));
        let mark = mark.get(..MARK).unwrap_or(&mark);
        key = format!("{}-{mark}", plain(image, LONGEST - MARK - 1));
    }
    let shared = Shared {
        image: image.to_string(),
        ..Shared::default()
    };
    users.insert(key.clone(), shared);
    key
}

/// The image's own name and its tag as a label of at most `most` letters.
fn plain(image: &SharedImage, most: usize) -> String {
    let r = image.reference();
    let name = r.repository().rsplit('/').next().unwrap_or_default();
    let whole = format!("{name}-{}", r.tag().unwrap_or_default()).to_ascii_lowercase();
    let mut label = String::new();
    for c in whole.chars() {
        match c {
            'a'..='z' | '0'..='9' => label.push(c),
            _ if label.is_empty() || label.ends_with('-') => {}
            _ => label.push('-'),
        }
    }
    label.truncate(most);
    label.trim_end_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn read(image: &str) -> SharedImage {
        SharedImage::read(image).unwrap()
    }

    #[test]
    fn one_image_is_one_container_and_two_are_two() {
        let mut users = Users::new();
        assert_eq!(find(&users, &read("postgres:18")), None);
        for same in ["postgres:18", "docker.io/library/postgres:18"] {
            assert_eq!(enter(&mut users, &read(same)), "postgres-18");
        }
        assert_eq!(
            enter(&mut users, &read("valkey/valkey:9.0-alpine")),
            "valkey-9-0-alpine"
        );
        assert_eq!(users.len(), 2);
        let other = read("ghcr.io/acme/postgres:18");
        let key = enter(&mut users, &other);
        assert!(key.starts_with("postgres-18-") && key.len() == 18, "{key}");
        assert_eq!(enter(&mut users, &other), key);
        assert_eq!(find(&users, &other), Some(key));
        // Tags that come to the same letters.
        assert_ne!(
            enter(&mut users, &read("valkey/valkey:9.0_alpine")),
            "valkey-9-0-alpine"
        );
    }

    #[test]
    fn a_key_is_a_label_however_long_the_image_is() {
        let mut users = Users::new();
        let tag = format!("18-{}", "x".repeat(120));
        for registry in ["", "ghcr.io/acme/", "ghcr.io/other/"] {
            let key = enter(&mut users, &read(&format!("{registry}some__name:{tag}-")));
            super::super::store::name(&key).unwrap();
        }
        assert_eq!(users.len(), 3);
    }
}
