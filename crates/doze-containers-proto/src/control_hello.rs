//! The control protocol's first line each way, in the shape of the stack daemon's (`doze-control`):
//! `{"hello":{"proto":1,"client":"cli","version":"1.0.0"}}`. The two protocols stay separate; a client that speaks
//! both greets each the same way.

use serde::{Deserialize, Serialize};

use crate::common::StreamTicket;

/// The first line each side sends: `{"hello":{...}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Greeting {
    /// The hello itself.
    pub hello: Hello,
}

/// What a hello says.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Hello {
    /// The control protocol number the sender speaks ([`crate::CONTROL_PROTO`]).
    pub proto: u32,
    /// Who is connecting, for the engine's log: `cli`, `app`, `aws`, `dzc`. Empty in the engine's own hello, as
    /// in the stack daemon's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
    /// The sender's version: the engine's in its answer, so a client can name an engine too old or too new.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// On a second connection: the ticket that makes this connection a byte stream (see the crate documentation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<StreamTicket>,
}

impl Greeting {
    /// A client's hello on a request connection.
    #[must_use]
    pub fn client(client: &str, version: &str) -> Self {
        Self {
            hello: Hello {
                proto: crate::CONTROL_PROTO,
                client: client.to_owned(),
                version: version.to_owned(),
                stream: None,
            },
        }
    }

    /// A client's hello that opens the byte stream `ticket` stands for.
    #[must_use]
    pub fn stream(client: &str, version: &str, ticket: StreamTicket) -> Self {
        let mut greeting = Self::client(client, version);
        greeting.hello.stream = Some(ticket);
        greeting
    }
}
