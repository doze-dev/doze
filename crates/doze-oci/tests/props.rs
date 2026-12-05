//! Nothing a person or a registry can send makes a parser panic, and what parses prints back to itself.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_oci::{
    Digest, ImageConfig, LayerKind, LayerLimits, Manifest, Platform, Reference, read_layer,
};
use proptest::prelude::*;

proptest! {
    #[test]
    fn any_text_as_a_reference(s in "\\PC{0,300}") {
        if let Ok(r) = s.parse::<Reference>() {
            let again: Reference = r.to_string().parse().unwrap();
            prop_assert_eq!(&again, &r);
            prop_assert!(!r.repository().contains(".."));
            prop_assert!(!r.repository().starts_with('/'));
        }
    }

    #[test]
    fn reference_like_text(s in "[a-zA-Z0-9.:/@_\\-\\[\\]]{0,80}") {
        if let Ok(r) = s.parse::<Reference>() {
            let again: Reference = r.to_string().parse().unwrap();
            prop_assert_eq!(&again, &r);
            let familiar: Reference = r.familiar().parse().unwrap();
            prop_assert_eq!(familiar, r);
        }
    }

    #[test]
    fn any_text_as_a_digest_or_platform(s in "\\PC{0,200}") {
        if let Ok(d) = s.parse::<Digest>() {
            prop_assert_eq!(d.to_string(), s.clone());
        }
        if let Ok(p) = s.parse::<Platform>() {
            prop_assert_eq!(p.to_string().parse::<Platform>().unwrap(), p);
        }
    }

    #[test]
    fn any_bytes_as_documents(bytes in proptest::collection::vec(any::<u8>(), 0..2000)) {
        let _ = Manifest::parse(&bytes, None);
        let _ = Manifest::parse(&bytes, Some("application/vnd.oci.image.index.v1+json"));
        let _ = ImageConfig::parse(&bytes);
    }

    #[test]
    fn digest_of_is_stable(bytes in proptest::collection::vec(any::<u8>(), 0..500)) {
        let d = Digest::of(&bytes);
        prop_assert_eq!(d.to_string().parse::<Digest>().unwrap(), d);
    }

    #[test]
    fn any_bytes_as_a_layer(bytes in proptest::collection::vec(any::<u8>(), 0..3000)) {
        let limits = LayerLimits { max_bytes: 1 << 20, ..LayerLimits::default() };
        for kind in [LayerKind::Tar, LayerKind::TarGzip, LayerKind::TarZstd] {
            let _ = read_layer(&bytes[..], kind, &limits, |entry, _| {
                assert!(!entry.path.split(|b| *b == b'/').any(|part| part == b".."));
                assert!(!entry.path.starts_with(b"/"));
                Ok(())
            });
        }
    }
}
