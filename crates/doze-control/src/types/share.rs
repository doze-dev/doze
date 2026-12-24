//! One stack's part of a shared container: what a stack's daemon asks the shared stack's, and is told (Rust daemon,
//! additive).

use crate::json::is_false;
use serde::{Deserialize, Serialize};

/// Who asks, and for what: `Request::share` of `share.join`, `share.ready` and `share.reset`.
///
/// The daemon takes the asker's word for its name and folder: the socket is open to this user's programs alone, and any
/// of them could say another's. What they guard against is two projects that both mean "their" part.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareAsk {
    /// The image, as the asking stack's doze.hcl names it: two that name the same one share a container.
    pub image: String,
    /// The asking stack's name, and the folder its doze.hcl is in.
    pub stack: String,
    pub dir: String,
    /// The asking stack has names off: it is told an address without one, if there is one.
    #[serde(skip_serializing_if = "is_false")]
    pub no_names: bool,
    /// `share.reset`: the part goes with its data, and is not made again.
    #[serde(skip_serializing_if = "is_false")]
    pub forget: bool,
}

/// A stack's part, as that stack alone is told of it: `Response::share`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareView {
    /// Where the container is reached, as `InstanceView::address`.
    pub address: String,
    /// The part's URL, with its password; empty when the container has none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// Which making of the part is there: another word each time the stack starts with none of its data. Empty while it
    /// is not made.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub made: String,
}

/// Without the URL, which has a password in it.
impl std::fmt::Debug for ShareView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareView")
            .field("address", &self.address)
            .field("made", &self.made)
            .finish_non_exhaustive()
    }
}

/// A stack that has a part in a shared container: `InstanceView::used_by`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsedBy {
    pub stack: String,
    /// The folder of its project.
    pub dir: String,
    /// Its part is made; `false` while it waits for the container's next start, or is being reset.
    pub made: bool,
    /// Why the last command for it failed, if it did.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// Its part is being deleted, to be made again: a `share.reset` that has not ended.
    #[serde(skip_serializing_if = "is_false")]
    pub resetting: bool,
}
