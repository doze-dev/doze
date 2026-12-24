use std::io;

use crate::digest::Digest;

/// What can go wrong with an image document, a reference or the store.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A digest string is not `sha256:` or `sha512:` followed by lowercase hex of the right length.
    #[error("not a valid digest: {0:?}")]
    BadDigest(String),
    /// An image reference does not follow the distribution grammar.
    #[error("not a valid image reference: {0}")]
    BadReference(String),
    /// A platform string is not `os/arch[/variant]`.
    #[error("not a valid platform: {0:?}")]
    BadPlatform(String),
    /// A document is larger than this crate will read.
    #[error("{what} is {len} bytes; the limit is {max}")]
    TooLarge {
        /// Which document.
        what: &'static str,
        /// Its size.
        len: u64,
        /// The limit.
        max: u64,
    },
    /// A document is not JSON of the expected shape.
    #[error("{what}: {source}")]
    Json {
        /// Which document.
        what: &'static str,
        /// Why it did not parse.
        source: serde_json::Error,
    },
    /// A document parsed but says something this crate refuses (too many layers, a foreign layer, an unknown schema).
    #[error("{0}")]
    Unsupported(String),
    /// A layer is not a tar this crate will read: damaged, or with a path that tries to leave the image.
    #[error("bad layer: {0}")]
    BadLayer(String),
    /// The bytes of a blob do not hash to the digest they were given under.
    #[error("content does not match {expected}: it is {actual}")]
    DigestMismatch {
        /// What the caller said it was.
        expected: Digest,
        /// What it is.
        actual: Digest,
    },
    /// A blob is not in the store.
    #[error("{0} is not in the store")]
    NotFound(Digest),
    /// A registry answered with an error.
    #[error("the registry answered {status} {code}: {message}")]
    Registry {
        /// The HTTP status.
        status: u16,
        /// The registry's error code (`MANIFEST_UNKNOWN`, `TOOMANYREQUESTS`, ...), if it gave one.
        code: String,
        /// Its message.
        message: String,
    },
    /// An image has no manifest for the platform asked for.
    #[error("no image for {wanted}; there are images for {available}")]
    NoPlatform {
        /// The platform asked for.
        wanted: String,
        /// The platforms the image has.
        available: String,
    },
    /// The connection to a registry failed or the registry did something a client must not follow.
    #[error("{0}")]
    Transport(String),
    /// The disk refused.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Why a download ended when its pull was told to stop, carried inside [`Error::Io`].
#[derive(Debug)]
pub(crate) struct Stopped;

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the pull was stopped")
    }
}

impl std::error::Error for Stopped {}

impl Error {
    /// The error of a pull that was told to stop ([`Puller::stop_when`](crate::Puller::stop_when)).
    #[cfg(feature = "store")]
    pub(crate) fn stopped() -> Error {
        Error::Io(io::Error::other(Stopped))
    }

    /// Whether this is a pull ending because it was told to stop, not a failure of the registry, the connection or
    /// the disk.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        matches!(self, Error::Io(e) if e.get_ref().is_some_and(|inner| inner.is::<Stopped>()))
    }
}
