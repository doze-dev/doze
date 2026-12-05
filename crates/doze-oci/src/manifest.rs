use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::digest::Digest;
use crate::error::Error;
use crate::platform::Platform;

/// The most bytes of a manifest or an index this crate reads (registries cap them at 4 MiB too).
pub const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
/// The most bytes of an image config this crate reads.
pub const MAX_CONFIG_BYTES: u64 = 8 * 1024 * 1024;
/// The most layers an image may have. Docker's own limit is 127; overlayfs needs one lower directory per layer.
pub const MAX_LAYERS: usize = 127;
const MAX_INDEX_ENTRIES: usize = 1024;

/// A manifest media type.
pub const OCI_MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";
/// A manifest media type.
pub const OCI_INDEX: &str = "application/vnd.oci.image.index.v1+json";
/// A manifest media type.
pub const DOCKER_MANIFEST: &str = "application/vnd.docker.distribution.manifest.v2+json";
/// A manifest media type.
pub const DOCKER_LIST: &str = "application/vnd.docker.distribution.manifest.list.v2+json";

/// A pointer to a blob: what it is, its address and its size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Descriptor {
    /// The media type of the blob.
    pub media_type: String,
    /// Its address.
    pub digest: Digest,
    /// Its size in bytes.
    pub size: u64,
    /// For an entry of an index: where the image runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<Platform>,
    /// Free-form notes. buildx marks attestation manifests here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub annotations: BTreeMap<String, String>,
    /// For an entry of an index or a referrers list: what kind of artifact the manifest is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_type: Option<String>,
    /// Other places the blob can be fetched from. Only foreign layers use it, and those are refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<String>,
}

impl Descriptor {
    /// Whether this index entry is an attestation (provenance, SBOM) and not an image to run.
    #[must_use]
    pub fn is_attestation(&self) -> bool {
        self.annotations
            .get("vnd.docker.reference.type")
            .is_some_and(|v| v == "attestation-manifest")
            || self.platform.as_ref().is_some_and(Platform::is_unknown)
    }
}

/// How a layer's bytes are packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerKind {
    /// A plain tar.
    Tar,
    /// A gzip-compressed tar: nearly every layer in the world.
    TarGzip,
    /// A zstd-compressed tar.
    TarZstd,
}

impl LayerKind {
    /// The packing a layer's media type names.
    ///
    /// # Errors
    /// A foreign (non-distributable) layer or a media type that is not a layer.
    pub fn of(media_type: &str) -> Result<Self, Error> {
        match media_type {
            "application/vnd.oci.image.layer.v1.tar" => Ok(Self::Tar),
            "application/vnd.oci.image.layer.v1.tar+gzip"
            | "application/vnd.docker.image.rootfs.diff.tar.gzip" => Ok(Self::TarGzip),
            "application/vnd.oci.image.layer.v1.tar+zstd" => Ok(Self::TarZstd),
            other => Err(Error::Unsupported(format!(
                "layer media type {:?}",
                clip(other)
            ))),
        }
    }
}

/// The manifest of one image for one platform: a config and its layers, lowest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageManifest {
    /// Always 2.
    pub schema_version: u32,
    /// The manifest's own media type, where it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// The image config blob.
    pub config: Descriptor,
    /// The layers, lowest first.
    pub layers: Vec<Descriptor>,
    /// What kind of artifact this is, when it is not an image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_type: Option<String>,
    /// The manifest this one is about (a signature's or an SBOM's image).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<Descriptor>,
    /// Free-form notes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub annotations: BTreeMap<String, String>,
}

/// A list of manifests, one for each platform (and attestations beside them).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageIndex {
    /// Always 2.
    pub schema_version: u32,
    /// The index's own media type, where it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// The entries.
    pub manifests: Vec<Descriptor>,
    /// What kind of artifact this is, when it is not an image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_type: Option<String>,
    /// The manifest this one is about (a signature's or an SBOM's image).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<Descriptor>,
    /// Free-form notes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub annotations: BTreeMap<String, String>,
}

impl ImageIndex {
    /// The entry to run on `wanted`: the first image that fits, preferring one whose variant is the same and never
    /// an attestation.
    #[must_use]
    pub fn select(&self, wanted: &Platform) -> Option<&Descriptor> {
        let fits = |d: &&Descriptor| {
            !d.is_attestation() && d.platform.as_ref().is_some_and(|p| wanted.accepts(p))
        };
        let exact = |d: &&Descriptor| d.platform.as_ref().is_some_and(|p| p == wanted);
        self.manifests
            .iter()
            .filter(fits)
            .find(exact)
            .or_else(|| self.manifests.iter().find(fits))
    }

    /// The platforms this index has images for, for a message that says what could have been asked for.
    #[must_use]
    pub fn platforms(&self) -> Vec<&Platform> {
        self.manifests
            .iter()
            .filter(|d| !d.is_attestation())
            .filter_map(|d| d.platform.as_ref())
            .collect()
    }
}

/// What a registry answers for a tag: one image or a list of them.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // one is parsed per pull; boxing would only move it
pub enum Manifest {
    /// One image.
    Image(ImageManifest),
    /// One image per platform.
    Index(ImageIndex),
}

impl Manifest {
    /// Reads a manifest. The `Content-Type` decides what it is if there is one, then the document's own `mediaType`,
    /// then its shape.
    ///
    /// # Errors
    /// Too large, not JSON, the old signed schema 1, too many layers or entries, or a foreign layer.
    pub fn parse(bytes: &[u8], content_type: Option<&str>) -> Result<Self, Error> {
        let manifest = Self::parse_any(bytes, content_type)?;
        if let Self::Image(image) = &manifest {
            image.check_layers()?;
        }
        Ok(manifest)
    }

    /// Reads a manifest as a registry must: like [`Manifest::parse`], but the layers may be of any media type (a
    /// signature, an SBOM and a Helm chart are manifests whose layers are not image layers).
    ///
    /// # Errors
    /// Too large, not JSON, the old signed schema 1, or too many layers or entries.
    pub fn parse_any(bytes: &[u8], content_type: Option<&str>) -> Result<Self, Error> {
        check_len("manifest", bytes, MAX_MANIFEST_BYTES)?;
        let probe: Probe = json("manifest", bytes)?;
        if probe.schema_version != 2 {
            return Err(Error::Unsupported(format!(
                "manifest schema version {}",
                probe.schema_version
            )));
        }
        let declared = content_type
            .map(|c| c.split(';').next().unwrap_or(c).trim())
            .or(probe.media_type.as_deref());
        let is_index = match declared {
            Some(OCI_INDEX | DOCKER_LIST) => true,
            Some(OCI_MANIFEST | DOCKER_MANIFEST) => false,
            Some(other) if content_type.is_some() => {
                return Err(Error::Unsupported(format!(
                    "manifest media type {:?}",
                    clip(other)
                )));
            }
            _ => probe.manifests.is_some(),
        };
        if is_index {
            let index: ImageIndex = json("image index", bytes)?;
            if index.manifests.len() > MAX_INDEX_ENTRIES {
                return Err(Error::Unsupported(format!(
                    "an index of {} entries",
                    index.manifests.len()
                )));
            }
            Ok(Self::Index(index))
        } else {
            let image: ImageManifest = json("image manifest", bytes)?;
            image.check()?;
            Ok(Self::Image(image))
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Probe {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    media_type: Option<String>,
    #[serde(default)]
    manifests: Option<serde::de::IgnoredAny>,
}

impl ImageManifest {
    fn check(&self) -> Result<(), Error> {
        if self.layers.len() > MAX_LAYERS {
            return Err(Error::Unsupported(format!(
                "an image of {} layers; the limit is {MAX_LAYERS}",
                self.layers.len()
            )));
        }
        Ok(())
    }

    /// Checks that every layer is one this crate can turn into a file system.
    ///
    /// # Errors
    /// A foreign layer, or a layer media type that is not an image layer's.
    pub fn check_layers(&self) -> Result<(), Error> {
        for layer in &self.layers {
            if !layer.urls.is_empty() {
                return Err(Error::Unsupported(
                    "a foreign layer (fetched from a URL outside the registry)".into(),
                ));
            }
            LayerKind::of(&layer.media_type)?;
        }
        Ok(())
    }

    /// The bytes to download for this image: the config and every layer.
    #[must_use]
    pub fn total_size(&self) -> u64 {
        self.layers
            .iter()
            .fold(self.config.size, |sum, l| sum.saturating_add(l.size))
    }
}

/// The image config: what to run and the identity of each unpacked layer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ImageConfig {
    /// The CPU architecture, as the builder wrote it.
    #[serde(default)]
    pub architecture: String,
    /// The operating system.
    #[serde(default)]
    pub os: String,
    /// The CPU variant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    /// When it was built, as written (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    /// What a container of this image runs by default.
    #[serde(default)]
    pub config: RuntimeConfig,
    /// The unpacked layers.
    #[serde(default)]
    pub rootfs: RootFs,
}

/// The defaults a container takes from its image. Keys are spelt as Docker spells them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct RuntimeConfig {
    /// `user`, `uid`, `user:group` or `uid:gid`; empty is root.
    #[serde(default, deserialize_with = "nullable")]
    pub user: String,
    /// `NAME=value` pairs.
    #[serde(default, deserialize_with = "nullable")]
    pub env: Vec<String>,
    /// The entrypoint; `None` if the image sets none.
    #[serde(default)]
    pub entrypoint: Option<Vec<String>>,
    /// The default arguments (or the command, with no entrypoint).
    #[serde(default)]
    pub cmd: Option<Vec<String>>,
    /// The working directory; empty is `/`.
    #[serde(default, deserialize_with = "nullable")]
    pub working_dir: String,
    /// `80/tcp` and the like; the values are empty objects.
    #[serde(default, deserialize_with = "nullable")]
    pub exposed_ports: BTreeMap<String, serde_json::Value>,
    /// Paths that get an anonymous volume.
    #[serde(default, deserialize_with = "nullable")]
    pub volumes: BTreeMap<String, serde_json::Value>,
    /// Labels.
    #[serde(default, deserialize_with = "nullable")]
    pub labels: BTreeMap<String, String>,
    /// The signal that asks the container to stop; empty is SIGTERM.
    #[serde(default, deserialize_with = "nullable")]
    pub stop_signal: String,
    /// The image's health check (a Docker extension that every engine honours).
    #[serde(default)]
    pub healthcheck: Option<HealthCheck>,
    /// The shell that runs shell-form commands and `CMD-SHELL` probes; `None` is `/bin/sh -c`.
    #[serde(default)]
    pub shell: Option<Vec<String>>,
    /// Seconds to wait after the stop signal before killing; `None` is the engine's default.
    #[serde(default)]
    pub stop_timeout: Option<i64>,
    /// Windows only: the command is already one escaped string.
    #[serde(default, deserialize_with = "nullable")]
    pub args_escaped: bool,
    /// Instructions for images built on this one. Kept so a config can be written back whole.
    #[serde(default, deserialize_with = "nullable")]
    pub on_build: Vec<String>,
}

/// A health check. Durations are nanoseconds, zero meaning the engine's default.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct HealthCheck {
    /// `["CMD", ...]`, `["CMD-SHELL", "..."]` or `["NONE"]`.
    #[serde(default, deserialize_with = "nullable")]
    pub test: Vec<String>,
    /// Time between probes.
    #[serde(default)]
    pub interval: i64,
    /// Time one probe may take.
    #[serde(default)]
    pub timeout: i64,
    /// Time after start in which failures do not count.
    #[serde(default)]
    pub start_period: i64,
    /// Failures in a row that make it unhealthy.
    #[serde(default)]
    pub retries: i64,
    /// Time between probes during the start period.
    #[serde(default)]
    pub start_interval: i64,
}

/// The identities of an image's unpacked layers.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RootFs {
    /// Always `layers`.
    #[serde(default, rename = "type")]
    pub kind: String,
    /// The digest of each layer's uncompressed tar, lowest first.
    #[serde(default)]
    pub diff_ids: Vec<Digest>,
}

impl ImageConfig {
    /// Reads an image config.
    ///
    /// # Errors
    /// Too large or not JSON of this shape.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        check_len("image config", bytes, MAX_CONFIG_BYTES)?;
        json("image config", bytes)
    }

    /// The platform the config says the image is for.
    #[must_use]
    pub fn platform(&self) -> Platform {
        Platform::new(
            &self.os,
            &self.architecture,
            self.variant.as_deref().unwrap_or(""),
        )
    }

    /// Checks the config belongs with `manifest`: one diff id for each layer.
    ///
    /// # Errors
    /// The counts differ, which means the registry served documents that do not go together.
    pub fn check_against(&self, manifest: &ImageManifest) -> Result<(), Error> {
        let (ids, layers) = (self.rootfs.diff_ids.len(), manifest.layers.len());
        if ids == layers {
            Ok(())
        } else {
            Err(Error::Unsupported(format!(
                "the config lists {ids} layers and the manifest {layers}"
            )))
        }
    }
}

/// Docker writes `null` where a field is unset; read it as the default.
fn nullable<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

fn check_len(what: &'static str, bytes: &[u8], max: u64) -> Result<(), Error> {
    let len = bytes.len() as u64;
    if len > max {
        Err(Error::TooLarge { what, len, max })
    } else {
        Ok(())
    }
}

fn json<'a, T: Deserialize<'a>>(what: &'static str, bytes: &'a [u8]) -> Result<T, Error> {
    serde_json::from_slice(bytes).map_err(|source| Error::Json { what, source })
}

fn clip(s: &str) -> String {
    s.chars().take(100).collect()
}
