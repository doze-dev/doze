//! The two contracts of Doze Containers (`docs/port/containers/PLAN.md`, section 3).
//!
//! ```text
//! doze CLI, doze-app, doze-cloud, the Docker socket shim
//!        |   control protocol: [`control`]   (a unix socket or named pipe on the host)
//!        v
//!   the engine daemon
//!        |   guest protocol: [`guest`]       (vsock into the VM; a socketpair on Linux, where there is no VM)
//!        v
//!   the agent: PID 1 in the VM, and the runtime
//! ```
//!
//! Both are newline-delimited JSON framed the way `doze-control` frames the stack daemon's protocol: a hello each
//! way that carries the protocol number, then any number of requests at once, each `{"id":N,"op":"...",...}` and
//! each answered by frames that carry its id. A unary request gets one `ok` or `err` frame. A stream gets an `ok`
//! (it has begun), any number of `event` frames, and one `end`; `{"id":N,"op":"cancel"}` ends it early.
//!
//! Bytes that are not JSON (a terminal, a log, a build context) never travel in these frames. A request that needs
//! them answers with a [`StreamTicket`]; the client opens a second connection, sends the ticket as its hello, and
//! from then on that connection is the raw byte stream, in both directions. That keeps an interactive terminal off
//! the JSON path and lets the Docker shim hand a hijacked connection straight through.
//!
//! Rules of change, which the tests hold: a field may be added (readers ignore what they do not know); a field's
//! meaning, an op's name and an error code never change; anything else is a new protocol number, and a peer with a
//! number the other does not speak is refused in the hello with [`ErrorCode::Protocol`].
//!
//! Changes made to protocol 1 before anything shipped (so they are not additions under the rules above, and
//! there is no peer that speaks the older form):
//!
//! - guest `start` and `exec` carry `plan`, a `doze_runspec::RunPlan`, where they carried `spec`, a
//!   `ProcessSpec`. A `ProcessSpec` alone could not say what to mount or limit, and the plan contains it. A line
//!   in the older form still parses (the unknown `spec` is ignored), has no plan, and is refused with
//!   [`ErrorCode::Protocol`] under its own request id.
//! - [`Fault`] gained the optional `exit_code`: Docker's 125, 126 or 127 for a process that could not be
//!   started. It is absent from every other fault, on both protocols, so every existing line reads as before.
//! - guest [`guest::Frame`] gained `not-ready`, sent in place of `ready` by an agent whose kernel lacks a needed
//!   feature; it names what is missing.
//!
//! - The control protocol's hello became `{"hello":{"proto":1,"client":"cli","version":"..."}}`
//!   ([`control::Greeting`]), the stack daemon's shape (`doze-control`), where it was a bare
//!   `{"proto":1,"peer":"cli"}`; the guest protocol keeps the bare [`Hello`].
//! - `engine.stop` refuses while containers run unless it carries `force` (the owner's rule for `doze containers
//!   stop` and `sleep`, 2026-12-03); before, it stopped them. It gained `exit`: the daemon exits after it.
//!
//! Additions to control protocol 1 under the rules above: the stream op `stats` and its event `stats`
//! ([`control::StatsView`]); `disk.reclaim`, answered by `reclaimed` ([`control::DiskReclaimView`]);
//! [`control::ContainerView`] gained `slept_at_ms`, `last_memory_bytes` and `wakes`, and [`control::EngineView`]
//! gained `since_ms`. Later (track E1c): `engine.warm`, which sets the warm window and keeps it;
//! `container.logs` gained `timestamps`; [`control::WakeView`] and the
//! `wake` event gained `client`; a pull's `layer` step gained `reference`; [`control::ImageView`] gained
//! `origin`; and each container of a `stats` sample gained `net_rx_bytes` and `net_tx_bytes`, from the guest's
//! `stats`, whose [`guest::ContainerStats`] gained `rx_bytes` and `tx_bytes`.
//! Later still: `container.sleep`, which puts a running container to sleep now, as its sleep rule would (doze's
//! stack daemon sleeps its containers with it, so that one it put to sleep reads `asleep`, not `exited`).
//! Later: `container.files` and `container.read`, a container's files as a person browses them ([`files`]):
//! answered by `files` and `chunk`, and refused while the VM sleeps unless they carry `wake`.
//! Later (one owner for the stock, 2026-12-13): `events` gained `stock`, and with it the events `image`,
//! `image-removed`, `volume`, `volume-removed` and `disk`, which a client that does not ask is never sent;
//! [`control::ImageView`] gained `used_by`; [`control::ContainerView`] gained `owner` (`stack` is still sent,
//! for older clients); [`control::EngineView`] gained `seq` (in `engine.status` only); a `stats` sample gained
//! `footprint_bytes`. A client reads an event it does not know as [`control::EventKind::Unknown`].
//! Later (2026-12-14): [`control::ContainerView`] gained `killed_after_secs`, so a stop someone asked for that
//! needed SIGKILL after the grace reads as stopped, not as a kill.
//! Later (2026-12-23): `container.ready`, which waits for a container's program to be ready, and
//! [`control::ContainerView`]'s `ready`, which says it ([`control::ReadyView`]); the labels `dev.doze.ready` and
//! `dev.doze.ready-within` name the probe and its time ([`labels`]).
//!
//! Additions to guest protocol 1 under the rules above (new ops, new answers, new optional fields; no line that
//! parsed before reads differently):
//!
//! - `list`, answered by `listed`: every container the agent holds, its state, its last exit, and for each
//!   process its ticket, pid, and how many bytes of output are held for it and how many were thrown away. It is
//!   what an engine asks first when it comes back to an agent that kept running.
//! - `exited` gained the optional `dropped_bytes` (absent when zero): output the agent threw away because nobody
//!   was connected to the process's stream and its bound was passed.
//! - `volume-create`, `volume-remove`, `volume-prune` and `volume-list`, answered by `done`, `pruned` and
//!   `volumes`. Names are checked by the agent (Docker's rule); labels and drivers are the engine's business and
//!   are not on this wire.
//!
//! - Networking, all additions: `uplink` (answered by `uplink`: what DHCP gave the VM's own interface),
//!   `network-create`, `network-remove` and `network-list` (answered by `networks`), `network-connect` and
//!   `network-disconnect` for a running container, `dns-replace` (a container's whole DNS view), `firewall` (the
//!   whole `doze_runspec::net::Policy`; the agent replaces its rules in one transaction) and `dial` (a TCP
//!   connection from the agent to a container's port, handed over as a stream under the ticket given; with the
//!   optional `"protocol":"udp"`, a connected UDP socket instead, whose stream carries each datagram after a
//!   two-byte big-endian length, both ways). `start`
//!   needs no change: the network is `RunPlan::net`. The engine decides everything (addresses, names, routes,
//!   what may talk to what); these requests carry decisions, and the agent refuses only what cannot be done
//!   (a network that is not there, an interface name the kernel would not take, a network still in use).
//!
//! - Anonymous volumes, as Docker has them: `volume-create` gained the optional `anonymous` (the engine draws
//!   the 64-hex name, makes the volume when the container is created and puts the name in the plan like any
//!   other; the agent keeps the mark with the volume), each volume of `volume-list` gained the optional
//!   `anonymous`, and `release` gained the optional `volumes`: the container's own anonymous volumes, removed
//!   with it (`docker rm -v`). A `release` without it removes no volume. A plan that mounts a volume without a
//!   name is refused by an agent that has a data disk: it has no name to keep the data under.
//! - The event `disk`: the data disk became full (`"full":true`) or has room again (`"full":false`), with its
//!   size and what is free. It is sent when the state changes and is kept for an engine that is away.
//!
//! - Bind mounts from the host, all additions: `share-add`, `share-remove` and `share-list` (answered by
//!   `shares`) say which directories of the host the VM can see, as virtio-fs devices, and where; a plan's bind
//!   mount with a host path as its source is then made from the share that holds the path, and refused by name
//!   if none does. `engine-sockets` names the host paths of the engine's own API socket: a bind of one of them
//!   becomes a Unix socket in the container, and each connection to it is announced by the new event
//!   `socket-connection`, which carries a ticket the engine connects to the stream port with. `file-events`
//!   (answered by `raised`) passes on that files changed on the host, so that inotify watchers in containers
//!   hear of it. `engine-ports` gives a running container ports on its own `127.0.0.1` that lead to the engine:
//!   each connection is announced by `socket-connection` with the port's name.
//!
//! - What the engine asks of a running container, all additions: `top` (answered by `processes`: each
//!   process with its id in the guest's numbering and in the container's, its user, state, CPU time and
//!   command line), `signal-process` (a signal to the one process a stream ticket names), `update` (a new
//!   plan's cgroup files, of which the changed ones are written; answered by `updated`), and a container's
//!   files: `archive-stat` (answered by `path`), `archive-get` and `export` (a tar archive read out on the
//!   stream whose ticket the request carries), `archive-put` (a tar archive written in on such a stream, and
//!   one `ok` or `err` line read back from it), and `changes` (answered by `changes`, or sent on a stream
//!   when the request carries a ticket). Every path is resolved inside the container's root.
//!
//! - A container's files as a person browses them, additions: `list-dir` (answered by `files`) and `read-file`
//!   (answered by `chunk`), read from the container's root as `archive-stat` reads it ([`files`]).
//!
//! How a stream connection goes on the guest side, which the types here do not show: the engine connects to the
//! agent's stream port and sends a [`Hello`] line whose `ticket` is the `stdio` of a `start` or `exec` it has
//! made. The agent answers with one line: its own [`Hello`], after which the connection is the process's bytes
//! (raw for a terminal; Docker's 8-byte stdout/stderr framing otherwise; the engine's half-close is the end of
//! standard input), or an `err` frame with id 0, after which it closes. A ticket has at most one connection at a
//! time, and may be connected to again after a connection ends, for as long as its process is held.
//!
//! A third port, the **dial port** (an addition), carries connections to published ports with no request per
//! connection: the engine sends one [`guest::PortDial`] line, the agent answers [`guest::DIAL_CONNECTED`] (or an
//! `err` frame), and the bytes go both ways as [`frames`] until each way's end frame; then the next session.
//! Which ports may be reached this way is what the last `firewall` policy publishes; nothing else is told.
//!
//! The control connection itself may close and be opened again: the agent keeps its containers, greets each new
//! connection with `ready` (or `not-ready`), and then sends the events (exits above all) that happened while
//! nobody was connected.
//!
//! This crate is types and a codec ([`wire`]). It opens no sockets.

pub mod control;
mod control_events;
mod control_hello;
mod control_meters;
mod control_owner;
mod control_ready;
mod control_settings;
mod control_views;
pub mod files;
pub mod frames;
pub mod guest;
mod guest_dial;
mod guest_host;
mod guest_listen;
mod guest_net;
mod guest_ops;
mod guest_replies;
pub mod labels;
pub mod shared;
pub mod wire;

mod b64;
mod common;

pub use common::{ErrorCode, Fault, Hello, StreamTicket};

/// The control protocol's number.
pub const CONTROL_PROTO: u32 = 1;
/// The guest protocol's number. 2: the agent in a VM serves every process's stream as a session on its dial port
/// ([`guest::PortDial`]), and says nothing of it in its features (1 named it with a feature, `stream-sessions`,
/// and an engine could fall back to the stream port). The engine and the agent are built together (the asset
/// manifest records the number), so an agent of another number is refused at its hello.
pub const GUEST_PROTO: u32 = 2;
