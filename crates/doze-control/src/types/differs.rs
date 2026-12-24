//! What a stack's doze.hcl asks of a shared container that others use with other settings (Rust daemon, additive): the
//! same words in a stack's `plan` and in the CLI's error with the code `differs`.

use super::share::ShareDiffers;
use serde::{Deserialize, Serialize};

/// One block that asks for a shared container whose settings are others: nothing is changed or stopped.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiffersView {
    /// The asking stack's block.
    pub instance: String,
    /// The shared container's name.
    pub name: String,
    /// Who uses it, and the names of the settings that differ.
    #[serde(flatten)]
    pub why: ShareDiffers,
}
