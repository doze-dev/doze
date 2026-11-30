//! Where a connection is in its login, and what that lets it ask for.
//!
//! The order is the one Apache Kafka 4.3.1 keeps and the `sasl-plain` recording shows. Before the handshake a
//! client may send one ApiVersions and then SaslHandshake; nothing else is answered, and a second ApiVersions is
//! not either. After the handshake only SaslAuthenticate is welcome; ApiVersions and SaslHandshake are answered
//! ILLEGAL_SASL_STATE and the connection is closed. Once logged in every API is served, except the two SASL
//! ones, which answer ILLEGAL_SASL_STATE and leave the connection as it was: a login never changes who a
//! connection is.
//!
//! The verdict is given on the request's header alone, so the body of a stranger's request is never decoded
//! for an API it may not use.
//!
//! A SaslHandshake at v0 asks for the oldest framing (Kafka before KIP-152): what follows the handshake is not Kafka
//! requests but the mechanism's raw tokens, each a size-prefixed frame of its own, answered by the server's raw token
//! (`RawHandshaken`, `RawChallenged`). Every Kafka major serves it, as the recorded brokers do.

use kafka_auth::scram::Awaiting;
use kafka_auth::{Mechanism, Principal};
use kafka_wire::messages::ApiKey;

pub(crate) mod steps;

/// A connection's login state. A broker with SASL off has none (the connection holds no `Session`).
#[derive(Debug)]
pub(crate) enum Session {
    /// Nothing proved yet. `versions_answered` is whether the one ApiVersions this state allows has been
    /// answered; an ApiVersions that was answered with an error (a version not served, a badly named client)
    /// does not use it up, as in Kafka.
    Unauthenticated { versions_answered: bool },
    /// The mechanism is chosen and the login is in progress: the first token is next.
    Handshaken(Mechanism),
    /// A SCRAM login whose first message was answered: the exchange it holds is waiting for the final one. It
    /// is the only state that holds anything a client made up (a nonce), and it is dropped with the connection.
    Challenged(Awaiting),
    /// As [`Session::Handshaken`] after a SaslHandshake v0: the next frame is the first raw token, not a request.
    RawHandshaken(Mechanism),
    /// As [`Session::Challenged`] after a SaslHandshake v0: the next frame is the final raw token.
    RawChallenged(Awaiting),
    /// Logged in, as this principal, for the life of the connection; `true` if with a delegation token.
    Authenticated(Principal, bool),
}

/// What to do with a request, given its API alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Read the body and serve it.
    Serve,
    /// Close the connection without an answer.
    Close,
    /// Answer ILLEGAL_SASL_STATE in the request's own shape, without reading its body. The connection then
    /// lives on if `stays_open` (logged in), and is closed otherwise (in the middle of a login).
    IllegalState { stays_open: bool },
}

impl Session {
    /// The state of a connection that has just arrived.
    pub(crate) fn new() -> Self {
        Self::Unauthenticated {
            versions_answered: false,
        }
    }

    /// What may be done with a request to `key` now.
    pub(crate) fn admit(&self, key: ApiKey) -> Verdict {
        use ApiKey::{ApiVersions, SaslAuthenticate, SaslHandshake};
        match (self, key) {
            (
                Self::Unauthenticated {
                    versions_answered: false,
                },
                ApiVersions,
            )
            | (Self::Unauthenticated { .. }, SaslHandshake)
            | (Self::Handshaken(_) | Self::Challenged(_), SaslAuthenticate) => Verdict::Serve,
            (Self::Handshaken(_) | Self::Challenged(_), ApiVersions | SaslHandshake) => {
                Verdict::IllegalState { stays_open: false }
            }
            (Self::Authenticated(..), SaslHandshake | SaslAuthenticate) => {
                Verdict::IllegalState { stays_open: true }
            }
            (Self::Authenticated(..), _) => Verdict::Serve,
            (
                Self::Unauthenticated { .. }
                | Self::Handshaken(_)
                | Self::Challenged(_)
                | Self::RawHandshaken(_)
                | Self::RawChallenged(_),
                _,
            ) => Verdict::Close,
        }
    }

    /// An ApiVersions was answered with the list of APIs: the one before the handshake is used.
    pub(crate) fn versions_answered(&mut self) {
        if let Self::Unauthenticated { versions_answered } = self {
            *versions_answered = true;
        }
    }

    /// Whether the next frame is a raw SASL token (after a SaslHandshake v0) and not a request.
    pub(crate) fn wants_raw_token(&self) -> bool {
        matches!(self, Self::RawHandshaken(_) | Self::RawChallenged(_))
    }

    /// Whether the login is complete.
    pub(crate) fn is_authenticated(&self) -> bool {
        matches!(self, Self::Authenticated(..))
    }

    /// Whether the connection logged in with a delegation token.
    pub(crate) fn by_token(&self) -> bool {
        matches!(self, Self::Authenticated(_, true))
    }

    /// Who the connection is, once it has logged in.
    pub(crate) fn principal(&self) -> Option<&Principal> {
        match self {
            Self::Authenticated(p, _) => Some(p),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
