//! What a reset of an instance would do (`resetplan`) and what it did (`reset`, for a container): Rust daemon,
//! additive.

use crate::json::is_zero_i64;
use serde::{Deserialize, Serialize};

/// What a reset deletes and leaves; the sentences are doze-display's ([`ResetView::words`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResetView {
    pub deletes: Vec<ResetItemView>,
    /// What the block uses that is not the block's to delete, each with why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub leaves: Vec<ResetItemView>,
    /// The tasks that ran against the old data. They run again when they are next needed, if it starts `empty`; if not,
    /// only when asked for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub again: Vec<String>,
    /// What is awake and needs one of `again`: they run when it is restarted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub restart: Vec<String>,
    /// The tasks that are done and reached the old data only through an app. They stay done, though it starts `empty`, and
    /// run only when asked for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub through: Vec<String>,
    /// It starts empty: nothing it writes to is left.
    pub empty: bool,
    /// Why a reset would delete nothing now; empty when it can go ahead.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub refused: String,
}

/// One thing a reset deletes, or leaves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResetItemView {
    /// `container`, `volume`, `unnamed volume` or `folder`.
    pub what: String,
    /// The engine's name for it, or the folder's path.
    pub name: String,
    /// The bytes it holds; 0: not known.
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub bytes: i64,
    /// Why it is left, or goes when doze.hcl does not name it; empty when there is nothing to say.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
}

impl ResetItemView {
    /// The `what` called `name`.
    #[must_use]
    pub fn new(what: &str, name: &str) -> ResetItemView {
        ResetItemView {
            what: what.to_owned(),
            name: name.to_owned(),
            ..ResetItemView::default()
        }
    }

    /// The same, for this reason.
    #[must_use]
    pub fn because(self, why: impl Into<String>) -> ResetItemView {
        ResetItemView {
            why: why.into(),
            ..self
        }
    }
}

impl ResetView {
    /// The same, for the words.
    #[must_use]
    pub fn words(&self) -> doze_display::Reset {
        let items = |all: &[ResetItemView]| {
            all.iter()
                .map(|i| doze_display::ResetItem {
                    what: i.what.clone(),
                    name: i.name.clone(),
                    bytes: i.bytes,
                    why: i.why.clone(),
                })
                .collect()
        };
        doze_display::Reset {
            deletes: items(&self.deletes),
            leaves: items(&self.leaves),
            again: self.again.clone(),
            restart: self.restart.clone(),
            through: self.through.clone(),
            empty: self.empty,
            refused: self.refused.clone(),
        }
    }
}
