//! An image's name, taken apart: the one reading of it, for the Compose reader, the table of known images and
//! `doze add`.

/// `registry:5000/team/app:1.2@sha256:…` as its parts; a part it does not have is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Image<'a> {
    /// Without its tag and digest, as it is written.
    pub name: &'a str,
    pub tag: &'a str,
    pub digest: &'a str,
}

/// Where Docker Hub's images are also served, before the name Docker Hub has for them.
const MIRRORS: [&str; 6] = [
    "docker.io/",
    "index.docker.io/",
    "registry-1.docker.io/",
    "registry.hub.docker.com/",
    "mirror.gcr.io/",
    "public.ecr.aws/docker/",
];

impl<'a> Image<'a> {
    pub fn read(image: &'a str) -> Image<'a> {
        let (rest, digest) = image.split_once('@').unwrap_or((image, ""));
        // A colon before the last `/` is a registry's port.
        let (name, tag) = match rest.rsplit_once(':') {
            Some((name, tag)) if !tag.contains('/') => (name, tag),
            _ => (rest, ""),
        };
        Image { name, tag, digest }
    }

    /// The name as Docker Hub's short one: `postgres` for `public.ecr.aws/docker/library/postgres`. An image of
    /// another registry keeps its whole name.
    pub fn repository(&self) -> &'a str {
        let hub = MIRRORS.iter().find_map(|m| self.name.strip_prefix(m));
        let name = hub.unwrap_or(self.name);
        name.strip_prefix("library/").unwrap_or(name)
    }

    /// The last part of its name: `app` of `ghcr.io/team/app`.
    pub fn short(&self) -> &'a str {
        self.name.rsplit('/').next().unwrap_or(self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_is_its_name_tag_and_digest() {
        for (image, want) in [
            ("postgres", ("postgres", "", "")),
            ("postgres:16", ("postgres", "16", "")),
            ("localhost:5000/x", ("localhost:5000/x", "", "")),
            ("localhost:5000/x:1", ("localhost:5000/x", "1", "")),
            ("postgres@sha256:ab", ("postgres", "", "sha256:ab")),
            ("a/b:4@sha256:ab", ("a/b", "4", "sha256:ab")),
            ("", ("", "", "")),
        ] {
            let i = Image::read(image);
            assert_eq!((i.name, i.tag, i.digest), want, "{image}");
        }
    }

    #[test]
    fn a_mirror_s_name_is_docker_hub_s() {
        for (image, want) in [
            ("docker.io/library/postgres:17", "postgres"),
            ("docker.io/bitnami/kafka:3", "bitnami/kafka"),
            ("public.ecr.aws/docker/library/postgres:16", "postgres"),
            ("mirror.gcr.io/library/redis", "redis"),
            ("mirror.gcr.io/valkey/valkey:9", "valkey/valkey"),
            (
                "localhost:5000/library/postgres",
                "localhost:5000/library/postgres",
            ),
            ("ghcr.io/me/postgres", "ghcr.io/me/postgres"),
        ] {
            assert_eq!(Image::read(image).repository(), want, "{image}");
        }
        assert_eq!(Image::read("ghcr.io/me/app:1").short(), "app");
    }
}
