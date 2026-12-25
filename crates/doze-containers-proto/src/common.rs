use serde::{Deserialize, Serialize};

/// The guest protocol's first line each way: `{"proto":2,"peer":"engine"}`. The control protocol's is
/// [`crate::control::Greeting`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// The protocol number the sender speaks.
    pub proto: u32,
    /// Who the sender is, for logs: `engine`, `agent`.
    pub peer: String,
    /// The sender's version, for logs and for the diagnostics bundle.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// On a second connection: the ticket that makes this connection a byte stream (see the crate documentation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<StreamTicket>,
}

/// The right to open one byte stream, once. Unguessable, and useless after it is used or after a short time.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StreamTicket(pub String);

/// Why a request failed. The codes are part of the contract: clients branch on them, and they never change meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    /// The peers do not share a protocol number.
    Protocol,
    /// The request was malformed or asked for something that cannot be.
    Invalid,
    /// No such container, image, volume or network.
    NotFound,
    /// The name is taken, or the thing is in a state that forbids this (running, in use).
    Conflict,
    /// The thing is already as asked (already started, already stopped). Not a failure to most callers.
    Unchanged,
    /// It was asked for only if nothing uses the thing, and something does (`container.sleep` with `if_unused`); the
    /// message says what. Sent only to a client that asked so, since one from before it cannot read it.
    InUse,
    /// The engine does not do this, and says so instead of pretending.
    Unsupported,
    /// The VM, or a service, could not be started. Nothing was retried.
    WakeFailed,
    /// The host refused: disk full, permission, a missing kernel feature (named in the message).
    Host,
    /// A registry refused or could not be reached.
    Registry,
    /// The request was cancelled, or its connection went away.
    Cancelled,
    /// A fault of ours.
    Internal,
}

/// An error on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{message}")]
pub struct Fault {
    /// What kind of failure.
    pub code: ErrorCode,
    /// A sentence for a person.
    pub message: String,
    /// What they can do about it, when there is something.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// For a process that could not be started: the exit code Docker reports for it (127 no such program, 126
    /// it cannot be run, 125 anything else before the program ran). Absent for every other fault.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<u8>,
}

impl Fault {
    /// A fault with no hint.
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
            exit_code: None,
        }
    }

    /// The same fault with the exit code of a process that could not be started.
    #[must_use]
    pub fn with_exit_code(mut self, exit_code: u8) -> Self {
        self.exit_code = Some(exit_code);
        self
    }
}
