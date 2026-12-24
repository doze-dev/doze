//! The image a shared container is asked for by. Two projects share one when they name the same image, so there is one
//! reading of a reference, here, for doze.hcl and for the daemon: `postgres:18` and `docker.io/library/postgres:18` are
//! the same, `postgres:18.1` and `postgres:18.3` are not.

use doze_hcl::value::quote::go_quote;
use doze_oci::Reference;
use std::fmt;

/// An image whose tag says a version.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SharedImage {
    reference: Reference,
    version: u32,
}

impl SharedImage {
    /// Reads `image` as doze.hcl or a request writes it; an error says what is wrong with it. A tag that does not start
    /// with a version (`latest`, or none) is refused: a project's data outlives the image it was made with, and nothing
    /// would say which version it is for.
    pub fn read(image: &str) -> Result<SharedImage, String> {
        let reference: Reference = image.parse().map_err(|_| {
            format!(
                "{} is not an image: want one such as \"postgres:18\"",
                go_quote(image)
            )
        })?;
        match reference.tag().and_then(version) {
            Some(version) => Ok(SharedImage { reference, version }),
            None => Err(format!(
                "{} does not say which version the data is for: write one in its tag, as in \"{}:18\"",
                go_quote(image),
                name(&reference)
            )),
        }
    }

    /// Its name on its registry, both spelled out: `docker.io/library/postgres`.
    #[must_use]
    pub fn repository(&self) -> String {
        repository(&self.reference)
    }

    /// The number its tag starts with: 18 for `18`, `18.3` and `18-alpine`.
    #[must_use]
    pub fn version(&self) -> u32 {
        self.version
    }

    /// The whole reference, normalised.
    #[must_use]
    pub fn reference(&self) -> &Reference {
        &self.reference
    }
}

/// As a person writes it: `postgres:18`, `valkey/valkey:9`, `ghcr.io/org/db:2`.
impl fmt::Display for SharedImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reference.familiar())
    }
}

pub(crate) fn repository(r: &Reference) -> String {
    format!("{}/{}", r.registry(), r.repository())
}

/// A reference's name without its tag, as a person writes it.
pub(crate) fn name(r: &Reference) -> String {
    let full = repository(r);
    full.parse().map_or(full, |bare: Reference| bare.familiar())
}

fn version(tag: &str) -> Option<u32> {
    let digits = tag.bytes().take_while(u8::is_ascii_digit).count();
    tag.get(..digits)?.parse().ok()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::SharedImage;

    fn read(s: &str) -> SharedImage {
        SharedImage::read(s).unwrap()
    }

    #[test]
    fn two_spellings_of_one_image_are_the_same() {
        for same in [
            "docker.io/library/postgres:18",
            "docker.io/postgres:18",
            "index.docker.io/library/postgres:18",
            "library/postgres:18",
        ] {
            assert_eq!(read("postgres:18"), read(same), "{same}");
            assert_eq!(read(same).to_string(), "postgres:18");
        }
        for other in [
            "postgres:18.1",
            "postgres:18-alpine",
            "ghcr.io/library/postgres:18",
            "localhost:5000/postgres:18",
        ] {
            assert_ne!(read("postgres:18"), read(other), "{other}");
        }
        assert_ne!(read("postgres:18.1"), read("postgres:18.3"));
    }

    #[test]
    fn a_tag_starts_with_the_version() {
        for (image, version) in [
            ("postgres:18", 18),
            ("postgres:18.3-trixie", 18),
            ("postgres:18beta1", 18),
            ("valkey/valkey:9.0.1-alpine", 9),
        ] {
            assert_eq!(read(image).version(), version, "{image}");
        }
        let pinned = format!("postgres:18@sha256:{}", "ab".repeat(32));
        assert_eq!(read(&pinned).version(), 18);
        let bare = pinned.replace(":18@", "@");
        for none in [
            "postgres",
            "postgres:latest",
            "postgres:alpine",
            "postgres:99999999999",
            "localhost:5000/postgres",
            &bare,
        ] {
            let e = SharedImage::read(none).unwrap_err();
            assert!(
                e.contains(none) && e.contains("does not say which version the data is for"),
                "{none}: {e}"
            );
            assert!(e.contains("postgres:18\""), "{none}: {e}");
        }
        for bad in ["", " ", "a b:1", "Postgres:18", "postgres:"] {
            let e = SharedImage::read(bad).unwrap_err();
            assert!(e.contains("is not an image"), "{bad}: {e}");
        }
    }

    #[test]
    fn its_name_is_spelled_out() {
        assert_eq!(
            read("postgres:18").repository(),
            "docker.io/library/postgres"
        );
        assert_eq!(
            read("valkey/valkey:9").repository(),
            "docker.io/valkey/valkey"
        );
    }
}
