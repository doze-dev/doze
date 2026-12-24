//! What a load asks about a container that projects share (`shared = true`, docs/port/containers/stack-block.md): where
//! this stack reaches it, and the URL of its own part of it. Only the daemon that runs it knows either, so the loader
//! asks through [`Shares`], as it asks [`crate::Modules`] about a module. The shape pass asks for neither: `shared`
//! stands in for the answer.

use crate::shared_image::SharedImage;

/// The stack that asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Who<'a> {
    /// Its name, as a DNS label.
    pub stack: &'a str,
    /// Its folder, absolute.
    pub dir: &'a str,
    /// Whether its names are on: with names off it is given the loopback address.
    pub names: bool,
}

/// What a stack is told of a shared container.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Joined {
    /// `host:port`.
    pub address: String,
    /// How this stack signs in to its own part.
    pub url: String,
}

/// The URL has a password in it, so it is not printed.
impl std::fmt::Debug for Joined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Joined")
            .field("address", &self.address)
            .field("url", &(!self.url.is_empty()).then_some("…"))
            .finish()
    }
}

/// Who answers for the containers projects share.
pub trait Shares: Send + Sync {
    /// The shared container of `image`, for the stack `who`. `None`: there is nobody to ask, and the loader stands in
    /// for the answer. An error says why this stack cannot have it; the loader puts `container "<name>": ` before it and
    /// points at the block.
    fn join(&self, who: Who<'_>, image: &SharedImage) -> Result<Option<Joined>, String>;

    /// Whether doze can share `image`; an error says why not, and what it can share. Known from the binary alone
    /// ([`crate::recipes`]), so every pass asks it.
    fn recipe(&self, image: &SharedImage) -> Result<(), String> {
        crate::recipes::doze()?.has(image)
    }
}

/// Nobody to ask: a load that only checks the file (`doze lint`), and tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoShares;

impl Shares for NoShares {
    fn join(&self, _who: Who<'_>, _image: &SharedImage) -> Result<Option<Joined>, String> {
        Ok(None)
    }
}
