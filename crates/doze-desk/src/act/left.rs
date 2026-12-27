//! What a stack's last action left to say, kept until the person puts it away.

use super::Failure;

/// Of one stack.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Left {
    /// It did not work.
    pub failed: Option<Failure>,
    /// What its last start said of data, a sentence each: what it does without, and how to have it back.
    pub without: Vec<String>,
}

/// The headline over [`Left::without`]; true whether the stack came up or not.
#[must_use]
pub fn unused_data(stack: &str) -> String {
    format!("Something to know about {stack}’s data")
}
