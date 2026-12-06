use std::fmt;
use std::str::FromStr;

use crate::digest::Digest;
use crate::error::Error;

const DEFAULT_REGISTRY: &str = "docker.io";
const DEFAULT_TAG: &str = "latest";
/// The distribution spec's limit on a whole name.
const MAX_NAME: usize = 255;
const MAX_TAG: usize = 128;

/// An image reference, normalised the way the Docker CLI does it: `alpine` is `docker.io/library/alpine:latest`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Reference {
    registry: String,
    repository: String,
    tag: Option<String>,
    digest: Option<Digest>,
}

impl Reference {
    /// The registry host, with a port if it has one: `docker.io`, `ghcr.io`, `localhost:5000`.
    #[must_use]
    pub fn registry(&self) -> &str {
        &self.registry
    }

    /// The registry host to connect to. Docker Hub's name is not where its API lives.
    #[must_use]
    pub fn endpoint_host(&self) -> &str {
        if self.registry == DEFAULT_REGISTRY {
            "registry-1.docker.io"
        } else {
            &self.registry
        }
    }

    /// The repository path on that registry: `library/alpine`, `org/app`.
    #[must_use]
    pub fn repository(&self) -> &str {
        &self.repository
    }

    /// The tag, if one was given or none and no digest was (then `latest`).
    #[must_use]
    pub fn tag(&self) -> Option<&str> {
        self.tag.as_deref()
    }

    /// The digest, if the reference pins one.
    #[must_use]
    pub fn digest(&self) -> Option<&Digest> {
        self.digest.as_ref()
    }

    /// What goes after `/manifests/`: the digest if there is one (it wins over a tag), else the tag.
    #[must_use]
    pub fn manifest_id(&self) -> String {
        match (&self.digest, &self.tag) {
            (Some(d), _) => d.to_string(),
            (None, Some(t)) => t.clone(),
            (None, None) => DEFAULT_TAG.to_owned(),
        }
    }

    /// The same repository pinned to `digest`, with the tag kept for display.
    #[must_use]
    pub fn with_digest(&self, digest: Digest) -> Self {
        Self {
            digest: Some(digest),
            ..self.clone()
        }
    }

    /// The short form a person typed or expects to read: `alpine`, `alpine:3.20`, `ghcr.io/org/app`.
    #[must_use]
    pub fn familiar(&self) -> String {
        let name = match (
            self.registry == DEFAULT_REGISTRY,
            self.repository.strip_prefix("library/"),
        ) {
            (true, Some(rest)) if !rest.contains('/') => rest.to_owned(),
            (true, _) => self.repository.clone(),
            (false, _) => format!("{}/{}", self.registry, self.repository),
        };
        let tag = match (&self.tag, &self.digest) {
            (Some(t), _) if t != DEFAULT_TAG || self.digest.is_some() => format!(":{t}"),
            (Some(_), None) => String::new(),
            _ => String::new(),
        };
        match &self.digest {
            Some(d) => format!("{name}{tag}@{d}"),
            None => format!("{name}{tag}"),
        }
    }
}

impl Reference {
    /// Whether `name` is a repository path a registry accepts (`org/app`; lowercase, no registry host).
    #[must_use]
    pub fn is_valid_repository(name: &str) -> bool {
        name.len() <= MAX_NAME && valid_repository(name)
    }

    /// Whether `tag` is a tag a registry accepts.
    #[must_use]
    pub fn is_valid_tag(tag: &str) -> bool {
        valid_tag(tag)
    }
}

impl fmt::Display for Reference {
    /// The full form, with the registry and `library/` spelt out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.registry, self.repository)?;
        if let Some(t) = &self.tag {
            write!(f, ":{t}")?;
        }
        if let Some(d) = &self.digest {
            write!(f, "@{d}")?;
        }
        Ok(())
    }
}

impl FromStr for Reference {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Error> {
        let bad = |why: &str| {
            Error::BadReference(format!(
                "{why}: {:?}",
                s.chars().take(100).collect::<String>()
            ))
        };
        if s.is_empty() || s.len() > MAX_NAME + MAX_TAG + 200 {
            return Err(bad("empty or too long"));
        }
        let (rest, digest) = match s.rsplit_once('@') {
            Some((rest, d)) => (
                rest,
                Some(d.parse::<Digest>().map_err(|_| bad("bad digest"))?),
            ),
            None => (s, None),
        };
        let (name, tag) = split_tag(rest);
        if tag.is_some_and(|t| !valid_tag(t)) {
            return Err(bad("bad tag"));
        }
        let (registry, repository) = split_domain(name);
        if !valid_registry(&registry) {
            return Err(bad("bad registry"));
        }
        if repository.len() + registry.len() + 1 > MAX_NAME || !valid_repository(&repository) {
            return Err(bad("bad repository"));
        }
        let tag = match (tag, &digest) {
            (Some(t), _) => Some(t.to_owned()),
            (None, None) => Some(DEFAULT_TAG.to_owned()),
            (None, Some(_)) => None,
        };
        Ok(Self {
            registry,
            repository,
            tag,
            digest,
        })
    }
}

/// `name:tag` into its parts. A colon is a tag's only after the last slash (before it, it is a port).
fn split_tag(s: &str) -> (&str, Option<&str>) {
    let after_slash = s.rfind('/').map_or(0, |i| i + 1);
    match s.get(after_slash..).and_then(|last| last.rfind(':')) {
        Some(i) => {
            let at = after_slash + i;
            (s.get(..at).unwrap_or(s), s.get(at + 1..))
        }
        None => (s, None),
    }
}

/// The Docker CLI's rule: the first component is a registry if it has a dot or a colon, is `localhost`, or has a
/// capital; otherwise the name is on Docker Hub, and a one-part name there lives under `library/`.
fn split_domain(name: &str) -> (String, String) {
    let (first, rest) = match name.split_once('/') {
        Some((f, r)) => (f, Some(r)),
        None => (name, None),
    };
    let is_domain = rest.is_some()
        && (first.contains(['.', ':'])
            || first == "localhost"
            || first.bytes().any(|b| b.is_ascii_uppercase()));
    match (is_domain, rest) {
        (true, Some(r)) => {
            let host = if first == "index.docker.io" {
                DEFAULT_REGISTRY
            } else {
                first
            };
            let repo = if host == DEFAULT_REGISTRY && !r.contains('/') {
                format!("library/{r}")
            } else {
                r.to_owned()
            };
            (host.to_owned(), repo)
        }
        _ if name.contains('/') => (DEFAULT_REGISTRY.to_owned(), name.to_owned()),
        _ => (DEFAULT_REGISTRY.to_owned(), format!("library/{name}")),
    }
}

fn valid_tag(t: &str) -> bool {
    let mut bytes = t.bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    t.len() <= MAX_TAG
        && bytes.next().is_some_and(word)
        && bytes.all(|b| word(b) || b == b'.' || b == b'-')
}

/// A host (`a.b-c`, `localhost`, `[::1]`) with an optional `:port`.
fn valid_registry(r: &str) -> bool {
    let (host, port) = match r.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((addr, tail)) => (addr, tail.strip_prefix(':')),
            None => return false,
        },
        None => match r.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (r, None),
        },
    };
    let port_ok =
        port.is_none_or(|p| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()));
    let host_ok = if r.starts_with('[') {
        !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
    } else {
        host.split('.').all(|label| {
            let b = label.as_bytes();
            let edge = |x: Option<&u8>| x.is_some_and(u8::is_ascii_alphanumeric);
            edge(b.first())
                && edge(b.last())
                && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-')
        })
    };
    host_ok && port_ok
}

/// Lowercase path components of `[a-z0-9]+` joined by one of `.`, `_`, `__` or dashes.
fn valid_repository(repo: &str) -> bool {
    !repo.is_empty() && repo.split('/').all(valid_component)
}

fn valid_component(c: &str) -> bool {
    let alnum = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let b = c.as_bytes();
    let (Some(first), Some(last)) = (b.first(), b.last()) else {
        return false;
    };
    if !alnum(*first) || !alnum(*last) {
        return false;
    }
    let mut i = 0;
    while i < b.len() {
        let here = b.get(i).copied().unwrap_or(0);
        if alnum(here) {
            i += 1;
            continue;
        }
        // a separator run must be `.`, `_`, `__` or only dashes, and must be followed by a letter or digit
        let run_end = b
            .get(i..)
            .map_or(0, |t| t.iter().take_while(|x| !alnum(**x)).count());
        let run = b.get(i..i + run_end).unwrap_or_default();
        let ok = run == b"." || run == b"_" || run == b"__" || run.iter().all(|x| *x == b'-');
        if !ok {
            return false;
        }
        i += run_end;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(s: &str) -> Reference {
        s.parse().unwrap()
    }

    #[test]
    fn docker_hub_names_are_normalised() {
        assert_eq!(r("alpine").to_string(), "docker.io/library/alpine:latest");
        assert_eq!(
            r("alpine:3.20").to_string(),
            "docker.io/library/alpine:3.20"
        );
        assert_eq!(
            r("grafana/grafana").to_string(),
            "docker.io/grafana/grafana:latest"
        );
        assert_eq!(
            r("index.docker.io/library/redis:7").to_string(),
            "docker.io/library/redis:7"
        );
        assert_eq!(
            r("index.docker.io/redis").to_string(),
            "docker.io/library/redis:latest"
        );
        assert_eq!(r("alpine").endpoint_host(), "registry-1.docker.io");
    }

    #[test]
    fn other_registries_are_kept() {
        let x = r("ghcr.io/org/app:1.2");
        assert_eq!(
            (x.registry(), x.repository(), x.tag()),
            ("ghcr.io", "org/app", Some("1.2"))
        );
        let l = r("localhost:5000/team/x");
        assert_eq!(
            (l.registry(), l.repository(), l.tag()),
            ("localhost:5000", "team/x", Some("latest"))
        );
        assert_eq!(r("localhost/x").registry(), "localhost");
        assert_eq!(r("[::1]:5000/x").registry(), "[::1]:5000");
        assert_eq!(r("Registry.Example/x").registry(), "Registry.Example");
        assert_eq!(l.endpoint_host(), "localhost:5000");
    }

    #[test]
    fn a_port_is_not_a_tag() {
        let x = r("example.com:8443/app");
        assert_eq!(
            (x.registry(), x.repository(), x.tag()),
            ("example.com:8443", "app", Some("latest"))
        );
    }

    #[test]
    fn digests_win_over_tags() {
        let d = format!("sha256:{}", "ab".repeat(32));
        let x = r(&format!("alpine:3.20@{d}"));
        assert_eq!(x.tag(), Some("3.20"));
        assert_eq!(x.manifest_id(), d);
        let y = r(&format!("alpine@{d}"));
        assert_eq!(y.tag(), None);
        assert_eq!(y.familiar(), format!("alpine@{d}"));
        assert_eq!(r("alpine:3.20").manifest_id(), "3.20");
    }

    #[test]
    fn familiar_form_is_short() {
        assert_eq!(r("docker.io/library/alpine:latest").familiar(), "alpine");
        assert_eq!(r("alpine:3.20").familiar(), "alpine:3.20");
        assert_eq!(r("grafana/grafana:10").familiar(), "grafana/grafana:10");
        assert_eq!(r("ghcr.io/org/app").familiar(), "ghcr.io/org/app");
        assert_eq!(r("docker.io/library/a/b").familiar(), "library/a/b");
    }

    #[test]
    fn repository_grammar() {
        for ok in ["a", "a/b", "a.b/c_d", "a/b__c", "a/b--c", "a/b-c.d", "0/1"] {
            assert!(r(&format!("example.com/{ok}")).repository() == ok, "{ok}");
        }
        for bad in [
            "",
            ":",
            "/x",
            "x/",
            "a/B",
            "x.io/A/b",
            "a//b",
            "a/-b",
            "a/b-",
            "a/b___c",
            "a/b._c",
            "a/b..c",
            "a b",
            "a/b:",
            "a/b:-x",
            "a/b@",
            "a/b@sha256:xyz",
            "..",
            "a/../b",
            "a:b:c",
            "ex ample.com/x",
        ] {
            assert!(bad.parse::<Reference>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn tag_limits() {
        assert!(
            format!("a:{}", "x".repeat(128))
                .parse::<Reference>()
                .is_ok()
        );
        assert!(
            format!("a:{}", "x".repeat(129))
                .parse::<Reference>()
                .is_err()
        );
    }

    #[test]
    fn display_parses_back() {
        for s in [
            "alpine",
            "ghcr.io/org/app:1.2",
            "localhost:5000/x:y",
            "grafana/grafana",
        ] {
            let x = r(s);
            assert_eq!(r(&x.to_string()), x);
        }
    }
}
