//! What a load asks about a shared container a `use` block names (docs/port/containers/stack-block.md, "`use`"): where
//! this stack reaches it, and the URL of its own part of it. Only the shared stack's daemon knows either, so the
//! loader asks through [`Shares`], as it asks [`crate::Modules`] about a module. The shape pass asks nobody: `uses`
//! stands in for the answer.

use doze_hcl::value::quote::go_quote;
use std::path::Path;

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

/// What a stack is told of a shared container it uses.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Joined {
    /// `host:port`.
    pub address: String,
    /// How this stack signs in to its own part; empty when the container gives no URL.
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

/// Who answers for the shared stack.
pub trait Shares: Send + Sync {
    /// The shared container `container`, for the stack `who`. `None`: there is nobody to ask, and the loader stands in
    /// for the answer. An error says why this stack cannot use it; the loader puts `use "<name>": ` before it and
    /// points at the block.
    fn join(&self, who: Who<'_>, container: &str) -> Result<Option<Joined>, String>;

    /// Whether doze has a recipe for a shared container of this name, which `doze up` adds to the shared stack. Known
    /// from the binary alone, so the shape pass may ask it.
    fn has_recipe(&self, _container: &str) -> bool {
        false
    }
}

/// Nobody to ask: a load that only checks the file (`doze lint`), and tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoShares;

impl Shares for NoShares {
    fn join(&self, _who: Who<'_>, _container: &str) -> Result<Option<Joined>, String> {
        Ok(None)
    }
}

/// The shared stack's doze.hcl, as the messages name it.
pub(crate) fn file(home: &str) -> String {
    doze_projects::shared::dir(Path::new(home))
        .join("doze.hcl")
        .display()
        .to_string()
}

/// Why a stack cannot use `container`, when the shared stack under `home` declares only `declared` and doze has no
/// recipe for it.
#[must_use]
pub fn not_declared(home: &str, container: &str, declared: &[String]) -> String {
    let add = format!(
        "there is no shared container {}. Add it to {}",
        go_quote(container),
        file(home)
    );
    if declared.is_empty() {
        format!("{add}. The shared stack has no containers yet")
    } else {
        format!("{add}, or name one of: {}", declared.join(", "))
    }
}
