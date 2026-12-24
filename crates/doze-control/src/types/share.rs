//! Containers that projects share: what a project's daemon asks the one that runs them, and is told (Rust daemon,
//! additive).

use crate::json::is_false;
use serde::{Deserialize, Serialize};

/// A project: its name, and the folder its doze.hcl is in, which is what tells two of one name apart.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareProject {
    pub name: String,
    pub dir: String,
}

/// Who asks, and for what: `Request::share` of the `share.` ops, and of `subscribe` (there `project` alone).
///
/// The daemon takes the asker's word for its name and folder: the socket is open to this user's programs alone, and any
/// of them could say another's. What they guard against is two projects that both mean "their" part.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareAsk {
    pub project: ShareProject,
    /// `share.join`, `share.ready`, `share.quiet`: the shared container's name, which is all that says which it is.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// `share.join`, `share.ready`: its settings, resolved. The values of `environment` are among them, so this is
    /// never shown.
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    pub settings: serde_json::Value,
    /// `share.join`, `share.ready`: a person agreed that it is changed to these settings for every project using it.
    #[serde(skip_serializing_if = "is_false")]
    pub change: bool,
    /// `share.join`: answer as it would, and change nothing.
    #[serde(skip_serializing_if = "is_false")]
    pub check: bool,
    /// `share.keep`: every shared container the project's doze.hcl has now. An empty list says that it has none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// `share.quiet`: the data that the project's apps were stopped for (`InstanceView::data`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub data: String,
    /// The image, as the asking stack's doze.hcl names it: two that name the same one share a container.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image: String,
    /// The asking stack's name, and the folder its doze.hcl is in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub stack: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub dir: String,
    /// The asking stack has names off: it is told an address without one, if there is one.
    #[serde(skip_serializing_if = "is_false")]
    pub no_names: bool,
    /// `share.reset`: the part goes with its data, and is not made again.
    #[serde(skip_serializing_if = "is_false")]
    pub forget: bool,
}

/// Without the settings: a value of `environment` may be a password.
impl std::fmt::Debug for ShareAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareAsk")
            .field("project", &self.project)
            .field("name", &self.name)
            .field("change", &self.change)
            .field("names", &self.names)
            .field("data", &self.data)
            .finish_non_exhaustive()
    }
}

/// What `share.join` and `share.ready` answer: `Response::share`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareView {
    /// Where the container is reached, as `InstanceView::address`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub address: String,
    /// Which data is in it (`InstanceView::data`): another word whenever it starts empty. From `share.join` it is
    /// empty until the container was first made.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub data: String,
    /// Instead of the two above, when other projects use it with other settings (the code `differs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub differs: Option<ShareDiffers>,
    /// The part's URL, with its password; empty when the container has none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// Which making of the part is there: another word each time the stack starts with none of its data. Empty while it
    /// is not made.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub made: String,
}

/// Why a shared container is not given: other projects use it, with other settings. Nothing was changed or stopped.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareDiffers {
    /// The other projects that use it.
    pub projects: Vec<ShareProject>,
    /// The settings that differ, by name, never with a value: `command`, `environment.POSTGRES_PASSWORD`.
    pub settings: Vec<String>,
}

/// Without the URL, which has a password in it.
impl std::fmt::Debug for ShareView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareView")
            .field("address", &self.address)
            .field("made", &self.made)
            .field("data", &self.data)
            .field("differs", &self.differs)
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
}
