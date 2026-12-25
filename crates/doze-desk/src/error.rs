//! Why the hub could not do what was asked.

/// A verb or an action the hub could not send, or that failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The stack has no daemon (Go `ErrNotRunning`).
    #[error("the stack is not running")]
    NotRunning,
    /// The daemon is not answering, so nothing was sent: dialling would hang and then say something worse (Go
    /// `ErrNotResponding`).
    #[error("the daemon is not answering: nothing was sent")]
    NotResponding,
    /// doze's own process for the shared containers is away: it is on its way back, and nothing was sent.
    #[error("doze is bringing the shared containers back: nothing was sent, try again in a moment")]
    Restarting,
    /// The daemon answered with an error, or the connection failed.
    #[error(transparent)]
    Control(#[from] doze_control::Error),
    /// The daemon said done, and the containers engine says otherwise (a stack's container still awake after its
    /// sleep or off): what to say, in doze-containers-view's words.
    #[error("{0}")]
    NotDone(String),
}
