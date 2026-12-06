//! OCI images, as far as Doze Containers needs them before anything runs.
//!
//! This crate is the first stage (E1) of `docs/port/containers/PLAN.md` and depends on nothing of the rest of doze
//! except the file seam. It has no runtime, no sockets and no UI, so everything here is a pure function of bytes or
//! a file system, and everything that reads bytes from outside is bounded and fuzzable.
//!
//! - [`Digest`] and [`Verifier`]: `sha256:` and `sha512:` content addresses, parsed strictly, computed as bytes stream by.
//! - [`Reference`]: `alpine`, `ghcr.io/org/app:1.2`, `localhost:5000/x@sha256:...`, normalised the way the Docker CLI does it.
//! - [`Platform`]: `linux/arm64/v8`, with the aliases real images and hosts use.
//! - [`Manifest`], [`ImageManifest`], [`ImageIndex`], [`ImageConfig`]: the documents of an image, from OCI and from
//!   Docker's older media types, with the size and layer limits that keep a hostile registry from costing memory.
//! - [`BlobStore`]: content-addressed files under one directory; a blob is whole and verified or it is not there.
//!
//! - [`read_layer`]: a layer's tar, from gzip or zstd, as a stream of checked entries with whiteouts recognised and its
//!   diff id computed on the way. Nothing is unpacked onto the host.
//! - [`write_erofs`]: a layer converted to an EROFS image for the guest to mount, written in one pass.
//! - [`Puller`]: an image pulled from a registry into the store, every byte checked against its digest, over an HTTP
//!   transport the caller supplies.
//! - [`Challenge`], [`parse_challenge`], [`token_url`]: a registry's `WWW-Authenticate` challenge and the token
//!   request it asks for, as the pull client reads them. The engine's registry session uses them, so there is one
//!   parser.
//!
//! The registry server is a crate of its own (`doze-registry`).
//!
//! Everything that hashes, reads layers, writes EROFS, pulls or stores is the default feature `store` (and with it
//! `doze-fs`, `sha2`, `flate2` and `ruzstd`). Without it the crate is the value types alone (digests, references,
//! platforms and the image documents) and serde: what a client of the engine's control protocol names
//! (`doze-containers-client`), at the weight of serde alone.

mod digest;
#[cfg(feature = "store")]
mod erofs;
mod error;
#[cfg(feature = "store")]
mod layer;
mod manifest;
mod platform;
#[cfg(feature = "store")]
mod pull;
mod reference;
#[cfg(feature = "store")]
mod store;

#[cfg(feature = "store")]
pub use digest::Verifier;
pub use digest::{Algorithm, Digest};
#[cfg(feature = "store")]
pub use erofs::{DirIndex, ErofsSummary, Meta, ReadErofs, read_erofs, write_erofs};
pub use error::Error;
#[cfg(feature = "store")]
pub use layer::{EntryKind, LayerEntry, LayerLimits, LayerSummary, read_layer};
pub use manifest::{
    DOCKER_LIST, DOCKER_MANIFEST, Descriptor, HealthCheck, ImageConfig, ImageIndex, ImageManifest,
    LayerKind, MAX_CONFIG_BYTES, MAX_LAYERS, MAX_MANIFEST_BYTES, Manifest, OCI_INDEX, OCI_MANIFEST,
    RootFs, RuntimeConfig,
};
pub use platform::Platform;
#[cfg(feature = "store")]
pub use pull::{
    Challenge, Credentials, HttpRequest, HttpResponse, LayerTap, Progress, Pulled, Puller, TapSink,
    Transport, parse_challenge, token_url,
};
pub use reference::Reference;
#[cfg(feature = "store")]
pub use store::{BlobStore, Staged};
