//! What a stack's last action left to say, kept until the person puts it away.

use super::Failure;

/// Of one stack.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Left {
    /// It did not work.
    pub failed: Option<Failure>,
    /// The data that its containers start without since, a sentence each, with how to have it back.
    pub without: Vec<String>,
}

/// The headline over [`Left::without`]; true whether the stack came up or not.
#[must_use]
pub fn unused_data(stack: &str) -> String {
    format!("Some of {stack}’s data is not used any more")
}
