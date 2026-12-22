//! Pulling an image: the manifest for a platform, its config and its layers, from a registry into the blob store.
//!
//! Everything fetched is checked against the digest that named it before it is kept, so what a tag pointed at when
//! it was pulled is what the store holds, whoever served the bytes. The HTTP itself is the caller's ([`Transport`]).

mod auth;
mod fetch;
mod http;
mod parallel;
mod request;

use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use doze_fs::fs::Fs;

use crate::digest::{Digest, Verifier};
use crate::error::Error;
use crate::manifest::{ImageConfig, ImageManifest, MAX_CONFIG_BYTES, Manifest};
use crate::platform::Platform;
use crate::reference::Reference;
use crate::store::BlobStore;

pub use auth::{Challenge, parse_challenge, token_url};
pub use fetch::{LayerTap, TapSink};
pub use http::{HttpRequest, HttpResponse, Transport};

/// The `Authorization` value that last worked, and the registry and repository it was for, shared by the threads
/// of one pull.
type Authorization = Mutex<Option<(String, String)>>;

/// A user name and a password (or an access token used as one) for a registry.
#[derive(Clone)]
pub struct Credentials {
    /// The user name.
    pub username: String,
    /// The password or token.
    pub password: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// What a pull reports as it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// The manifest for the platform is known: this many layers, this many bytes in all.
    Resolved {
        /// Layers in the image.
        layers: usize,
        /// Bytes of config and layers.
        bytes: u64,
    },
    /// A layer is already in the store.
    Cached(Digest),
    /// A layer's download is starting.
    Fetching(Digest, u64),
    /// A layer is in the store.
    Fetched(Digest),
}

/// An image that is now wholly in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pulled {
    /// The digest of what the reference named: the index if there was one, else the manifest.
    pub top: Digest,
    /// The digest of the manifest for the platform.
    pub manifest_digest: Digest,
    /// That manifest.
    pub manifest: ImageManifest,
    /// The image config.
    pub config: ImageConfig,
}

/// Pulls images through one transport into one store.
pub struct Puller<'a, T: Transport, F: Fs> {
    transport: &'a T,
    store: &'a BlobStore<F>,
    tap: Option<&'a dyn LayerTap>,
    credentials: Option<Credentials>,
    plain_http: Vec<String>,
    /// The `Authorization` value that last worked, and the registry and repository it was for.
    authorization: Option<(String, String)>,
    /// The caller's word that nobody waits for this pull any more.
    stop: Option<&'a AtomicBool>,
    /// A parallel pull has failed: its other downloads end at their next read.
    lost: AtomicBool,
}

impl<T: Transport, F: Fs> fmt::Debug for Puller<'_, T, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Puller")
            .field("plain_http", &self.plain_http)
            .finish_non_exhaustive()
    }
}

fn hash_as(expected: &Digest, bytes: &[u8]) -> Digest {
    let mut verifier = Verifier::new(expected.algorithm());
    verifier.update(bytes);
    verifier.finish()
}

fn check(expected: &Digest, bytes: &[u8]) -> Result<(), Error> {
    let actual = hash_as(expected, bytes);
    if actual == *expected {
        Ok(())
    } else {
        Err(Error::DigestMismatch {
            expected: expected.clone(),
            actual,
        })
    }
}

impl<'a, T: Transport, F: Fs> Puller<'a, T, F> {
    /// A puller with no credentials, speaking HTTPS to everything but this machine.
    #[must_use]
    pub fn new(transport: &'a T, store: &'a BlobStore<F>) -> Self {
        Self {
            transport,
            store,
            tap: None,
            credentials: None,
            plain_http: Vec::new(),
            authorization: None,
            stop: None,
            lost: AtomicBool::new(false),
        }
    }

    /// Ends the pull once `stop` is set: nothing more is asked for, and a download in flight ends at its next
    /// read, with an error that [`Error::is_stopped`] knows. What was fetched whole stays in the store.
    #[must_use]
    pub fn stop_when(mut self, stop: &'a AtomicBool) -> Self {
        self.stop = Some(stop);
        self
    }

    /// Whether the caller told the pull to stop.
    fn told_to_stop(&self) -> bool {
        self.stop.is_some_and(|s| s.load(Ordering::Relaxed))
    }

    /// Whether to go on fetching: not once the caller said stop, nor once a parallel pull has failed.
    fn halted(&self) -> bool {
        self.told_to_stop() || self.lost.load(Ordering::Relaxed)
    }

    /// Hands each layer's bytes to `tap` as they arrive, besides storing them.
    #[must_use]
    pub fn with_tap(mut self, tap: &'a dyn LayerTap) -> Self {
        self.tap = Some(tap);
        self
    }

    /// Uses `credentials` for registries that ask.
    #[must_use]
    pub fn with_credentials(mut self, credentials: Credentials) -> Self {
        self.credentials = Some(credentials);
        self
    }

    /// Speaks plain HTTP to `registry` (a host with its port, as in a reference). This machine's own names
    /// (`localhost`, `127.0.0.1`, `[::1]`) need no listing, as with Docker.
    #[must_use]
    pub fn with_plain_http(mut self, registry: &str) -> Self {
        self.plain_http.push(registry.to_owned());
        self
    }

    fn base(&self, reference: &Reference) -> String {
        let host = reference.endpoint_host();
        let name = host.rsplit_once(':').map_or(
            host,
            |(name, port)| if port.contains(']') { host } else { name },
        );
        let local = matches!(name, "localhost" | "127.0.0.1" | "[::1]");
        let plain = local || self.plain_http.iter().any(|r| r == reference.registry());
        format!(
            "{}://{host}/v2/{}",
            if plain { "http" } else { "https" },
            reference.repository()
        )
    }

    /// Pulls the image `reference` names for `platform`. Layers already in the store are not fetched again.
    ///
    /// # Errors
    /// The registry refusing or not having it ([`Error::Registry`]), no image for the platform
    /// ([`Error::NoPlatform`]), anything not matching its digest, or the disk or the connection failing. What was
    /// fetched whole before the error stays in the store, so a retry starts from there.
    pub fn pull(
        &mut self,
        reference: &Reference,
        platform: &Platform,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Pulled, Error> {
        let (top, manifest_digest, manifest) = self.resolve(reference, platform)?;
        progress(Progress::Resolved {
            layers: manifest.layers.len(),
            bytes: manifest.total_size(),
        });
        let config = self.config(reference, &manifest)?;
        for layer in &manifest.layers {
            if self.told_to_stop() {
                return Err(Error::stopped());
            }
            self.layer(reference, layer, progress)?;
        }
        Ok(Pulled {
            top,
            manifest_digest,
            manifest,
            config,
        })
    }

    /// The manifest for the platform, and the documents that led to it kept in the store: the digest of what the
    /// reference named, the manifest's digest and the manifest.
    fn resolve(
        &mut self,
        reference: &Reference,
        platform: &Platform,
    ) -> Result<(Digest, Digest, ImageManifest), Error> {
        let (top_bytes, content_type) = self.manifest_bytes(reference, &reference.manifest_id())?;
        let top = match reference.digest() {
            Some(pinned) => check(pinned, &top_bytes).map(|()| pinned.clone())?,
            None => Digest::of(&top_bytes),
        };
        let (manifest_digest, manifest) =
            match Manifest::parse(&top_bytes, content_type.as_deref())? {
                Manifest::Image(manifest) => (top.clone(), manifest),
                Manifest::Index(index) => {
                    let chosen = index.select(platform).ok_or_else(|| Error::NoPlatform {
                        wanted: platform.to_string(),
                        available: index
                            .platforms()
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(", "),
                    })?;
                    let (bytes, _) = self.manifest_bytes(reference, &chosen.digest.to_string())?;
                    check(&chosen.digest, &bytes)?;
                    let Manifest::Image(manifest) = Manifest::parse(&bytes, None)? else {
                        return Err(Error::Unsupported("an index inside an index".into()));
                    };
                    self.store
                        .put_from(&bytes[..], Some(&chosen.digest), None)?;
                    (chosen.digest.clone(), manifest)
                }
            };
        self.store.put_from(&top_bytes[..], Some(&top), None)?;
        Ok((top, manifest_digest, manifest))
    }

    fn config(
        &mut self,
        reference: &Reference,
        manifest: &ImageManifest,
    ) -> Result<ImageConfig, Error> {
        let digest = &manifest.config.digest;
        let bytes = if self.store.size(digest)?.is_some() {
            self.store.read(digest, MAX_CONFIG_BYTES)?
        } else {
            let mut response = self.get(reference, &format!("/blobs/{digest}"), None)?;
            let bytes = http::read_capped(&mut response.body, "image config", MAX_CONFIG_BYTES)?;
            check(digest, &bytes)?;
            self.store.put_from(&bytes[..], Some(digest), None)?;
            bytes
        };
        let config = ImageConfig::parse(&bytes)?;
        config.check_against(manifest)?;
        Ok(config)
    }
}
