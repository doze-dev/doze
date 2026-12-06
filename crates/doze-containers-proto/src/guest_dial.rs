//! The agent's dial port: the line that opens a published port's session, and the byte that says it is connected.

use serde::{Deserialize, Serialize};

/// The first line of a session on the agent's dial port (vsock 10242): which published port of which container
/// it is for. No request on the control connection comes before it: the agent connects to the container's
/// address that the last `firewall` policy publishes for that container and port, and only to one it publishes.
/// It then writes [`DIAL_CONNECTED`], and the session is the bytes of both directions as [`crate::frames`], each
/// ended by an empty frame; or it writes one `err` frame (id 0) and closes the connection (`not-found` for a
/// port the policy does not publish, `host` with the refusal). Frames the engine sends after the line are the
/// client's and go to the container once it is connected. After both end frames the connection carries the next
/// session's line; either side may close it at any time, which ends a session cut short. The engine may open
/// connections, and leave them waiting, before it knows what they will be for.
///
/// A session may instead be a **stream session**: one that opens with a stream connection's hello (a
/// [`crate::Hello`] with its `stream` ticket) in place of a `PortDial` line is that process's stream, exactly as
/// on the stream port (the agent's hello line or one `err` line, then the bytes), except that every byte after
/// the hello, both ways, is in [`crate::frames`], and each direction's end is its empty frame and not a
/// half-close. A refusal is in the frames too, followed by the agent's end frame. After both end frames the
/// connection carries the next session's line, as after a port's. In the VM every process's stream is a stream
/// session: Virtualization.framework now and then loses a half-close on a vsock connection, either way, and the
/// end of a process's input then never reached it (`docker run -i alpine cat` waited for ever, 1 in about
/// 2,500), as the end of a published port's reply did not reach its client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortDial {
    /// The container.
    pub container: String,
    /// Its port (the published port's `container_port`).
    pub port: u16,
    /// How long, in milliseconds, the port may take to begin listening (a container the connection has just
    /// woken), as `dial`'s `wait_ms`: the agent tries again until it listens or the time is up, and the answer
    /// waits for that. Absent or 0: one attempt.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub wait_ms: u64,
}

/// The one byte the agent writes on a dial-port connection once the container's port is connected.
pub const DIAL_CONNECTED: u8 = 0;

#[allow(clippy::trivially_copy_pass_by_ref)] // WHY: the signature serde's `skip_serializing_if` calls
fn is_zero(n: &u64) -> bool {
    *n == 0
}
