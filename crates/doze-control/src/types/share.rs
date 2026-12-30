//! Containers that projects share: what a project's daemon asks the one that runs them, and is told (Rust daemon,
//! additive).

use crate::json::is_false;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
/// of them could say another's.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareAsk {
    pub project: ShareProject,
    /// `share.join`, `share.ready`, `share.quiet`: the shared container's name, which is all that says which it is.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// `share.join`, `share.ready`: its settings, resolved. None: it is wanted as it is now, whatever its settings, by a
    /// project that uses it already (else the code `not_a_user`). The values of `env` are among them, so this is
    /// never shown.
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    pub settings: serde_json::Value,
    /// `share.join`, `share.ready`: a person agreed that it is changed to these settings for every project using it.
    #[serde(skip_serializing_if = "is_false")]
    pub change: bool,
    /// With `change`: what that person was shown, the `differs` that a check answered. It covers no other project, setting
    /// or volume: with more than that the answer is `differs` again, and nothing is changed. None: whatever it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreed: Option<ShareDiffers>,
    /// `share.keep`: every shared container the project's doze.hcl has now. An empty list says that it has none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// `share.quiet`: the data that the project's apps were stopped for (`InstanceView::data`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub data: String,
    /// The asking project has names off: it is told an address without one, if there is one.
    #[serde(skip_serializing_if = "is_false")]
    pub no_names: bool,
    /// `share.join`: where the asking project was told that it is when it started, as `ShareView::address` and `ports` have
    /// it. A daemon whose record does not say where the container is puts it there again: the project's apps go on asking there.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub was: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub was_ports: BTreeMap<String, String>,
    /// `share.join`, `share.ready`: the asker may open the containers engine's socket. A daemon that may not ends for it.
    #[serde(skip_serializing_if = "is_false")]
    pub opens_engine: bool,
    /// `share.join`: answered as it would be, and nothing is changed: nothing on the record, no container made, changed or
    /// woken, and the project uses nothing that it did not use before.
    #[serde(skip_serializing_if = "is_false")]
    pub check: bool,
}

/// Without the settings: a value of `env` may be a password.
impl std::fmt::Debug for ShareAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShareAsk")
            .field("project", &self.project)
            .field("name", &self.name)
            .field("change", &self.change)
            .field("agreed", &self.agreed)
            .field("check", &self.check)
            .field("names", &self.names)
            .field("data", &self.data)
            .field("was", &self.was)
            .finish_non_exhaustive()
    }
}

/// What `share.join` and `share.ready` answer: `Response::share`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareView {
    /// Where the container is reached, as `InstanceView::address`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub address: String,
    /// Where each of its other ports is reached, by name.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub ports: std::collections::BTreeMap<String, String>,
    /// The answer to a `check` alone: it would be a port on 127.0.0.1 that is not chosen yet, so `address` is empty.
    #[serde(skip_serializing_if = "is_false")]
    pub new_port: bool,
    /// `address` is at the container's name, and the daemon that answers knows of second names (`doze_names::also`): the
    /// project may have a name of its own lead there. Not said by one from before them.
    #[serde(skip_serializing_if = "is_false")]
    pub second: bool,
    /// Which data is in it (`InstanceView::data`): another word whenever it starts empty. From `share.join` it is
    /// empty until the container was first made.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub data: String,
    /// From `share.ready`: it is awake and may still be setting itself up, with why one thinks so (`nothing listens on its
    /// port 5432 yet`). What needs it is not started before that is over. Not said by one from before this.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub at_work: String,
    /// Instead of the two above, when other projects use it with other settings (the code `differs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub differs: Option<ShareDiffers>,
    /// `share.join` with `check`: it is given, and made again with these settings, since no other project uses it; it then
    /// starts without what is in these volumes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unseen: Vec<UnseenVolume>,
}

/// A volume that a container has, and would not with other settings. It stays, and is not used.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(default)]
pub struct UnseenVolume {
    /// The engine's name of it.
    pub volume: String,
    /// The block's name of it; empty for one that only the image asked for.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Where the container has it.
    pub path: String,
}

/// Why a shared container is not given: other projects use it, with other settings. Nothing was changed or stopped.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareDiffers {
    /// The other projects that use it.
    pub projects: Vec<ShareProject>,
    /// The settings that differ, by the names doze.hcl gives them, a variable of `env` by its own, never with a value:
    /// `command`, `volume "data"`, `POSTGRES_PASSWORD`.
    pub settings: Vec<String>,
    /// The volumes it has now and would not have with the asked settings.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unseen: Vec<UnseenVolume>,
}

impl ShareDiffers {
    /// Whether one who was shown `shown` was shown all of this: every project by its folder, every setting and every volume.
    #[must_use]
    pub fn is_within(&self, shown: &ShareDiffers) -> bool {
        let project = |p: &ShareProject| shown.projects.iter().any(|s| s.dir == p.dir);
        let volume = |v: &UnseenVolume| shown.unseen.iter().any(|s| s.volume == v.volume);
        self.projects.iter().all(project)
            && self.settings.iter().all(|s| shown.settings.contains(s))
            && self.unseen.iter().all(volume)
    }
}
