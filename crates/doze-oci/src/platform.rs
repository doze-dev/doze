use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::Error;

/// Where an image runs: `linux/arm64/v8`. Held normalised, so `aarch64` and `arm64` are one thing.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Platform {
    /// `linux` or `windows`.
    pub os: String,
    /// `amd64`, `arm64`, `arm` and the rest of Go's names.
    #[serde(rename = "architecture")]
    pub arch: String,
    /// `v8`, `v7`, ... or empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub variant: String,
}

impl Platform {
    /// A normalised platform.
    #[must_use]
    pub fn new(os: &str, arch: &str, variant: &str) -> Self {
        let (arch, variant) =
            normalise_arch(&arch.to_ascii_lowercase(), &variant.to_ascii_lowercase());
        Self {
            os: os.to_ascii_lowercase(),
            arch,
            variant,
        }
    }

    /// Linux on this machine's architecture: what a container started here runs as.
    #[must_use]
    pub fn host_linux() -> Self {
        Self::new("linux", std::env::consts::ARCH, "")
    }

    /// Whether an image built for `candidate` runs where `self` is wanted. A variant the image leaves out matches any
    /// (the older manifests of arm64 images do), and one the request leaves out takes any.
    #[must_use]
    pub fn accepts(&self, candidate: &Platform) -> bool {
        self.os == candidate.os
            && self.arch == candidate.arch
            && (self.variant.is_empty()
                || candidate.variant.is_empty()
                || self.variant == candidate.variant)
    }

    /// Whether this is the placeholder `unknown/unknown` that buildx gives attestation manifests.
    #[must_use]
    pub fn is_unknown(&self) -> bool {
        self.os == "unknown" || self.arch == "unknown"
    }
}

fn normalise_arch(arch: &str, variant: &str) -> (String, String) {
    match (arch, variant) {
        ("x86_64" | "x86-64" | "amd64", _) => ("amd64".into(), String::new()),
        ("aarch64" | "arm64", "" | "8" | "v8") => ("arm64".into(), String::new()),
        ("aarch64" | "arm64", v) => ("arm64".into(), v.to_owned()),
        ("armhf", _) => ("arm".into(), "v7".into()),
        ("armel", _) => ("arm".into(), "v6".into()),
        ("arm", "" | "7") => ("arm".into(), "v7".into()),
        ("arm", "6") => ("arm".into(), "v6".into()),
        (a, v) => (a.to_owned(), v.to_owned()),
    }
}

impl FromStr for Platform {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        let bad = || Error::BadPlatform(s.chars().take(100).collect());
        let parts: Vec<&str> = s.split('/').collect();
        let (os, arch, variant) = match parts.as_slice() {
            [os, arch] => (*os, *arch, ""),
            [os, arch, variant] => (*os, *arch, *variant),
            _ => return Err(bad()),
        };
        let word = |p: &str| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        };
        if !word(os) || !word(arch) || (!variant.is_empty() && !word(variant)) {
            return Err(bad());
        }
        Ok(Self::new(os, arch, variant))
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.os, self.arch)?;
        if !self.variant.is_empty() {
            write!(f, "/{}", self.variant)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Platform {
        s.parse().unwrap()
    }

    #[test]
    fn aliases_become_one_thing() {
        assert_eq!(p("linux/aarch64"), p("linux/arm64/v8"));
        assert_eq!(p("linux/x86_64"), p("linux/amd64"));
        assert_eq!(p("Linux/AMD64"), p("linux/amd64"));
        assert_eq!(p("linux/arm"), p("linux/arm/v7"));
        assert_eq!(p("linux/arm64/v8").to_string(), "linux/arm64");
    }

    #[test]
    fn accepts_follows_the_variant_rule() {
        assert!(p("linux/arm64").accepts(&p("linux/arm64/v8")));
        assert!(p("linux/arm/v7").accepts(&p("linux/arm/v7")));
        assert!(!p("linux/arm/v7").accepts(&p("linux/arm/v6")));
        assert!(!p("linux/arm64").accepts(&p("linux/amd64")));
        assert!(!p("linux/amd64").accepts(&p("windows/amd64")));
    }

    #[test]
    fn rejects_malformed() {
        for bad in [
            "",
            "linux",
            "linux/",
            "/arm64",
            "linux/arm64/v8/x",
            "linux/ar m",
            "linux/../x",
        ] {
            assert!(bad.parse::<Platform>().is_err(), "{bad}");
        }
    }

    #[test]
    fn unknown_is_recognised() {
        assert!(p("unknown/unknown").is_unknown());
        assert!(!p("linux/amd64").is_unknown());
    }
}
