//! Why a connection to the engine did not begin.

use std::path::PathBuf;

/// A connection that did not begin. All kinds mean "no engine this client can use here" (the CLI's exit 10);
/// they differ in what fixes them.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// Nothing answers at the socket: it is not there, or nothing listens (no engine is installed or activated).
    #[error("no engine answers at {}: {why}", socket.display())]
    NoEngine {
        /// The socket tried.
        socket: PathBuf,
        /// What connecting said.
        why: std::io::Error,
    },
    /// Something answers but speaks another control protocol, or not this protocol at all: an engine from another
    /// version of Doze.
    #[error("{message}")]
    Protocol {
        /// A sentence for a person, naming both protocols where they are known.
        message: String,
        /// The protocol the engine said it speaks, when it said one.
        engine_proto: Option<u32>,
        /// The engine's version, when it said one.
        engine_version: Option<String>,
    },
    /// It runs, took the connection and does not say hello.
    #[error("{0}")]
    Silent(crate::patience::Silent),
    /// The connection broke during the hello.
    #[error("the connection to the engine failed during its hello: {0}")]
    Broken(String),
}
