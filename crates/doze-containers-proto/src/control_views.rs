//! What the engine reports about itself and what it holds: the VM, containers, images, volumes and the disk.

use std::collections::BTreeMap;

use doze_oci::{Digest, Platform};
use doze_runspec::ContainerRequest;
use serde::{Deserialize, Serialize};

use crate::common::Fault;
use crate::control::Sleep;
use crate::control_owner::Owner;
use crate::control_ready::ReadyView;

/// Where the VM is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VmPhase {
    /// Not running; nothing of ours uses memory.
    Asleep,
    /// Starting.
    Waking,
    /// Running.
    Awake,
    /// Stopping.
    Stopping,
    /// The last start failed; `EngineView::problem` says why.
    Failed,
}

/// The engine, as the Engine page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineView {
    /// Where the VM is. On Linux, where there is none, always `awake`.
    pub vm: VmPhase,
    /// The step a wake is at (`boot`, `agent`, `mounts`), so "starting" always has a name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// Why the last start failed, in a sentence, with what to do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<Fault>,
    /// The VM's physical memory footprint in bytes, when awake.
    #[serde(default)]
    pub footprint_bytes: u64,
    /// Containers running.
    pub running: u32,
    /// When the VM will sleep if nothing else happens: milliseconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleeps_at_ms: Option<u64>,
    /// The engine's version.
    pub version: String,
    /// How long a wake takes on this machine, in milliseconds: the median of the last real wakes. Absent until
    /// there has been one. What the Settings words quote (UX section 8, point 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wakes_in_ms: Option<u64>,
    /// What the VM holds on this machine while warm with nothing running, in bytes, as last measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warm_bytes: Option<u64>,
    /// The last time memory the guest had freed was given back to the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reclaim: Option<ReclaimView>,
    /// When the VM last became awake or asleep, milliseconds since the Unix epoch: "awake 41m", "asleep 2h".
    /// Absent until this daemon has seen it do either (a daemon that took a running VM over counts from then).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_ms: Option<u64>,
    /// The VM's last wake, kept so that a client that was not connected when the `wake` event went by can still
    /// say it (`last  woke in 431 ms for docker run`). Absent until there has been one, and from an engine that
    /// does not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_wake: Option<WakeView>,
    /// What needs the person now, for a client that connects after the `needs-you` events.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs_you: Vec<NeedsYouView>,
    /// The daemon's own resident memory in bytes, as it last measured itself: what the engine costs while the VM
    /// sleeps (`asleep · 7.9 MB`). Absent from an engine that does not measure it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daemon_bytes: Option<u64>,
    /// How long a first connection to a sleeping container's published port waits while the VM is asleep too, in
    /// milliseconds: the median of the last real ones (the VM's wake and the container's start together). Absent
    /// until there has been one, and from an engine that does not measure it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_wakes_in_ms: Option<u64>,
    /// The warm window in force, in seconds: how long the VM stays up after its last container stops, before it
    /// sleeps (0: it sleeps at once). Absent from an engine that does not say, and when it never sleeps by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warm_secs: Option<u64>,
    /// Why the VM went to sleep before its warm window ran out, in the engine's words (`memory was short`), while
    /// it is asleep. Absent when it slept on schedule, and from an engine that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slept_because: Option<String>,
    /// The number the engine's next event will get, as this view was made: in the answer to `engine.status` only
    /// (never in an `engine` event). A client that reads the lists after it and then asks for `events` from this
    /// number misses nothing that changed in between. Absent from an engine that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
}

/// Something needs the person, or no longer does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeedsYouView {
    /// The sentence, what to do, and a code. Kept flat, as today's line has it.
    #[serde(flatten)]
    pub fault: Fault,
    /// Which condition: `container-keeps-exiting`, `port-taken`, `pull-failed`, `wake-failed`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// What it is about: a container's id, an image reference, empty for the engine.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subject: String,
    /// The condition has ended: take the notice for (kind, subject) back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cleared: bool,
    /// When it began: milliseconds since the Unix epoch.
    #[serde(default)]
    pub since_ms: u64,
    /// The facts the sentence was made from: `port`, `protocol`, `holder_pid`, `holder_name`,
    /// `holder_container`, `exit_code`, `times`, `within_ms`, `image`, `reason`, `wants_login`, `step`, `problem`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub details: BTreeMap<String, String>,
}

/// One wake, as kept: of the VM or of a container from sleep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WakeView {
    /// What asked for it, in the engine's words: for a container `published port 5432`, `published port 5353/udp`,
    /// `exec`, `start` or `attach`; for the VM the same with ` of <id>` after them, or the call that woke it.
    pub cause: String,
    /// Milliseconds from the request until it was ready.
    pub took_ms: u64,
    /// The stages in order, each with its milliseconds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stages: Vec<(String, u64)>,
    /// When it was ready: milliseconds since the Unix epoch.
    pub at_ms: u64,
    /// Who asked, when the cause came over the control protocol: the client's name from its hello (`cli`,
    /// `app`, `top`), so a wake the live view asked for is not said as the command line's. Absent for a cause
    /// that is no client's (a published port, a Docker call), and from an engine that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
}

/// One reclaim: the balloon inflated and let go, so that pages the guest freed return to the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReclaimView {
    /// When: milliseconds since the Unix epoch.
    pub at_ms: u64,
    /// The VM's footprint before, in bytes.
    pub before_bytes: u64,
    /// After.
    pub after_bytes: u64,
    /// How long it took, in milliseconds.
    pub took_ms: u64,
    /// Whether containers were running (a reclaim under load) or none (an idle one).
    pub under_load: bool,
}

/// Where a container is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContainerPhase {
    /// Made, never started.
    Created,
    /// Running.
    Running,
    /// Asleep: stopped by the engine for being idle, and woken by a connection. To Docker clients it reads as
    /// running (decision D11 of `UX.md`: a sleeping service must never look dead).
    Asleep,
    /// Waking from sleep.
    Waking,
    /// Exited.
    Exited,
    /// Frozen: idle long enough that its processes are stopped in place, and not yet put to sleep (the stretch the
    /// app calls dozing). It still holds its memory; a connection thaws it at once. To Docker clients it reads as
    /// running. Added after the first engines: one that does not freeze before sleep never reports it.
    Dozing,
}

/// A container, from stored state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContainerView {
    /// Its id: 64 hex digits.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The image as it was named.
    pub image: String,
    /// The image's manifest digest.
    pub image_digest: Digest,
    /// Where it is.
    pub phase: ContainerPhase,
    /// Its exit code, once exited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// Once exited: whether the kernel killed it for want of memory (`true`), or not (`false`). Absent from an
    /// engine that does not say; an exit code of 137 alone does not mean it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oom: Option<bool>,
    /// `healthy`, `unhealthy` or `starting`, if it has a health check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<String>,
    /// The stack or Compose project it belongs to, for clients before [`ContainerView::owner`]: the engine still
    /// sends it so that they keep grouping. Read `owner`, which tells a doze stack from a Compose project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack: Option<String>,
    /// Who keeps it (a doze stack, a Compose project, no one), computed by the engine from its labels. Absent from
    /// an engine that does not say, which reads as no one.
    #[serde(default, skip_serializing_if = "Owner::is_none")]
    pub owner: Owner,
    /// Its `.doze` name, if it has one: the first of [`ContainerView::names`] that it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    /// Every `.doze` name it has or asked for: its own, then those its `dev.doze.domains` label asks for, each with
    /// the port it is fronted to and, for one refused, why. Empty from an engine that does not say.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<NameView>,
    /// Created at: milliseconds since the Unix epoch.
    pub created_ms: u64,
    /// Last started at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_ms: Option<u64>,
    /// What was asked for at create.
    pub request: ContainerRequest,
    /// When it sleeps.
    pub sleep: Sleep,
    /// When it last went to sleep (milliseconds since the Unix epoch), while it is asleep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slept_at_ms: Option<u64>,
    /// Its memory in bytes just before it last went to sleep: what sleeping it saves, as last measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_memory_bytes: Option<u64>,
    /// How many times it was woken from sleep, since it was created.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub wakes: u32,
    /// Its memory in bytes as last sampled, while it runs (or is frozen): what the list shows beside an awake
    /// container without opening a `stats` stream. Absent from an engine that does not keep it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
    /// Its last wake from sleep: what woke it, how long that took and when. Absent until it has been woken, and
    /// from an engine that does not send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_wake: Option<WakeView>,
    /// When it last had a connection or a request that counts against its sleep rule (milliseconds since the Unix
    /// epoch), while it runs: its sleep rule's clock runs from here, so `sleeps in 4:12` can be said. Absent when it
    /// has no sleep rule, while something holds it awake, and from an engine that cannot know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_since_ms: Option<u64>,
    /// Open connections on its published ports that the engine relays. Absent when the engine does not know (a
    /// port it does not relay, or an engine that does not count).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connections: Option<u32>,
    /// While it wakes: what the wake is for, in the words a finished wake's cause is written in (`connect :5432`,
    /// `exec`, `start`). Absent in every other phase, and from an engine that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waking_for: Option<String>,
    /// When its process last ended (milliseconds since the Unix epoch), while it is stopped: `exited (1) 5m` counts
    /// from here. Absent while it runs or sleeps, before its first run, and from an engine that does not say (a
    /// client then says no time: when it started is not when it stopped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_ms: Option<u64>,
    /// While it is stopped: who stopped it (`docker stop`, `doze`, `compose down`). Absent when it exited by
    /// itself, and from an engine that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_by: Option<String>,
    /// While it is stopped: its process did not end within the grace of a stop someone asked for (`stopped_by`),
    /// so the engine ended it with SIGKILL after this many seconds. Absent when it ended within the grace, when it
    /// was not stopped that way (a crash, a `docker kill`, out of memory), and from an engine that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub killed_after_secs: Option<u32>,
    /// The TCP ports it listens on, lowest first, as the engine last learned them from the guest agent (those on
    /// every address or one of its interfaces', not its loopback alone): ports it never exposed or published
    /// included. While it runs, what the engine last looked at; while it sleeps, the list from before it slept
    /// (nothing is woken to ask). `Some` of an empty list: it was looked at and listens on nothing. Absent before the
    /// first look, once exited, and from an engine that does not say: a client then shows nothing and never guesses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listening: Option<Vec<u16>>,
    /// The TCP ports it listens on its loopback alone (127.0.0.1, `::1`), lowest first, learned and kept as
    /// `listening` is: a dev server on its default address, which only a program inside the container reaches. A
    /// port in `listening` is not here. `Some` of an empty list: it was looked at and has none. Absent when
    /// `listening` is, and from an engine (or its agent) that does not say: a client then cannot tell a server on
    /// loopback from no server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loopback_only: Option<Vec<u16>>,
    /// While it runs: whether the program in it is ready, as the engine probes it from inside the VM (starting,
    /// ready, or not ready within its bound, and why). The one fact a client reads for it: none probes a published
    /// port itself. Absent while it does not run (asleep and waking included), and from an engine that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<ReadyView>,
    /// Not the engine's, and never sent: what a client knows of it from the doze that runs its stack.
    #[serde(skip)]
    pub told: Told,
}

/// What the doze that runs a container's stack says of it, which the engine cannot know. Empty where no doze was asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Told {
    /// The port of this machine that its stack serves it on, with the stack's names off.
    pub port: Option<u16>,
    /// It is stopped, because doze put it down when nobody used it any more: it reads as asleep.
    pub rests: bool,
}

/// One `.doze` name of a container.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameView {
    /// The name (`web.containers.doze`).
    pub host: String,
    /// The container's own TCP ports this name answers on, ascending: those it exposes (its image's `EXPOSE`,
    /// `--expose`) and publishes, never the front door's 80 and 443 (`db.containers.doze:5432`, with no `-p`).
    /// Empty for a label's name and from an engine that does not say (a client then has only the request's ports).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<u16>,
    /// The container port `http://<host>` goes to through the front door, once known: fixed by a label
    /// (`api.containers.doze@8080`, `dev.doze.http-port`) or found at the first connection. Absent while unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Whether that port speaks https (the front door then speaks TLS to it).
    #[serde(default, skip_serializing_if = "is_false")]
    pub https: bool,
    /// Why the container does not have this name, in words (`api.shop.doze: a label may name only names under
    /// containers.doze or under the container's own name`). Absent for a name it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // WHY: serde's skip_serializing_if passes a reference
fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[allow(clippy::trivially_copy_pass_by_ref)] // WHY: serde's skip_serializing_if passes a reference
fn is_false(b: &bool) -> bool {
    !*b
}

/// An image in the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageView {
    /// The manifest digest.
    pub digest: Digest,
    /// The references that name it.
    pub references: Vec<String>,
    /// Its platform.
    pub platform: Platform,
    /// Bytes on disk that only this image holds.
    pub unique_bytes: u64,
    /// Bytes it shares with other images.
    pub shared_bytes: u64,
    /// Pulled at: milliseconds since the Unix epoch. For an image that came another way ([`ImageView::origin`]),
    /// when it came.
    pub pulled_ms: u64,
    /// How it came, when not by a pull: `loaded` (`docker load`), `built`, `committed`, or `pushed` (to the
    /// engine's own registry). Absent for a pulled image, and from an engine that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The containers that use it (their ids), stopped ones included: the engine's rule for what a clean-up keeps.
    /// An image no container uses is what `disk.reclaim` would remove. Absent from an engine that does not say (a
    /// client then says nothing of use, and never works it out from the containers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_by: Option<Vec<String>>,
}

/// A volume.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeView {
    /// Its name.
    pub name: String,
    /// Bytes it holds.
    pub bytes: u64,
    /// The containers that mount it.
    pub used_by: Vec<String>,
    /// Whether the engine made it for an image's `VOLUME` and no one named it.
    pub anonymous: bool,
    /// Labels.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
}

/// What the engine holds on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DiskView {
    /// Image layers, as downloaded and as converted.
    pub images_bytes: u64,
    /// Containers' own writes.
    pub containers_bytes: u64,
    /// Volumes.
    pub volumes_bytes: u64,
    /// Build cache.
    pub build_cache_bytes: u64,
    /// Logs.
    pub logs_bytes: u64,
    /// Of all that, what a clean-up could give back without losing anything in use.
    pub reclaimable_bytes: u64,
}
