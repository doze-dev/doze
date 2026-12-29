//! What the daemon sends: frames (Go `Frame`), the response a frame carries (Go `Response`), and what goes in them.

use super::console::ConsoleFrame;
use super::instance::{InstanceView, StatView};
use super::journal::Event;
use crate::json::{is_false, is_zero_i64, is_zero_u64};
use crate::time::{GoDuration, Timestamp};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The first frame in each direction (Go `Hello`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hello {
    pub proto: i64,
    /// Who is connecting (`cli`, `dash`, `app`), for the daemon's log.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub client: String,
    /// The doze the daemon runs, in its answer: compiled in, so a daemon left running by an older build says so even
    /// after the program file was replaced in place. `None` from a daemon that predates the field, and from clients.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doze: Option<Build>,
}

/// Which doze a program is: what `doze --json version` says, and what a daemon says in its hello.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Build {
    /// `v0.2.0`, or `dev` for a development build.
    pub version: String,
    /// The module protocol major it speaks (0: it did not say).
    pub protocol: u16,
    /// The commit it was built from, when the build said.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub commit: String,
}

/// One message from the daemon (Go `Frame`). A unary request gets one frame with a response; a stream gets a
/// response as its acknowledgement, then topic frames, then one with `end`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frame {
    /// The request this answers.
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hello: Option<Hello>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response: Option<Response>,
    /// Set on the frame that refuses a connection (a protocol mismatch), and on an `end` that failed.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// See [`crate::Topic`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub topic: String,
    /// When a stats frame's readings were taken. Always sent; zero on other frames.
    pub at: Timestamp,
    /// An instances frame that carries every instance: the first, and any sent because a subscriber fell behind.
    #[serde(skip_serializing_if = "is_false")]
    pub snapshot: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<InstanceView>,
    /// On an instances frame: doze.hcl was read again without a restart, then (Rust daemon, additive).
    #[serde(skip_serializing_if = "Timestamp::is_zero")]
    pub reread: Timestamp,
    /// Instances gone since the last instances frame.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stats: Vec<StatView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<Event>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log: Option<LogFrame>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub console: Option<ConsoleFrame>,
    /// Closes a stream.
    #[serde(skip_serializing_if = "is_false")]
    pub end: bool,
}

/// The daemon's reply (Go `Response`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Response {
    pub ok: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// The error's kind (see [`crate::fault`]) when it has one more precise than `failed`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub code: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub listen: String,
    /// The reap window, for the countdown.
    #[serde(skip_serializing_if = "GoDuration::is_zero")]
    pub idle_timeout: GoDuration,
    /// The stack's name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub stack: String,
    /// The folder doze.hcl is in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub dir: String,
    /// When the daemon read doze.hcl. Go's `omitzero`.
    #[serde(skip_serializing_if = "Timestamp::is_zero")]
    pub loaded: Timestamp,
    /// When it last read doze.hcl again without a restart (the `reread` op; Rust daemon, additive).
    #[serde(skip_serializing_if = "Timestamp::is_zero")]
    pub reread: Timestamp,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<InstanceView>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    /// The same lines with their time, stream and run.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<LogFrame>,
    /// A builtin's sub-resources (`resources`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub resources: Vec<ResourceView>,
    /// The data actions it offers (`resources`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ActionView>,
    /// What who asked should know of what was done (`hold`: which of the data a killed program left; Rust daemon, additive).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// An admin action's result line (`admin`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub result: String,
    /// The `plan` op's answer, in the order `apply` would make them (Rust daemon, additive).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<ChangeView>,
    /// The `plan` op: the shared containers it asks for with other settings than they run with, while another stack
    /// uses them (Rust daemon, additive).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub differs: Vec<super::differs::DiffersView>,
    /// The `lint` op: module types whose blocks could not be checked, and why (Rust daemon, additive).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unchecked: Vec<UncheckedView>,
    /// The `outputs` op's answer, in the order doze.hcl declares them (Rust daemon, additive).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<OutputView>,
    /// The `value` op's part of a value (Rust daemon, additive).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<super::blocks::ValueView>,
    /// The `children` op's page (Rust daemon, additive).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<super::blocks::ChildrenView>,
    /// The `resetplan` op's answer, and what `reset` of a container did (Rust daemon, additive).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reset: Option<super::reset::ResetView>,
    /// The `data` op's answer, in the order asked (Rust daemon, additive).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub data: Vec<super::data::DataView>,
    /// An `admin` form's failure: the field it is about, for the form to mark (Rust daemon, additive).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub field: String,
    /// What the `share.` ops tell a project (Rust daemon, additive).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share: Option<super::share::ShareView>,
}

/// One instance-tagged log line (Go `LogFrame`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogFrame {
    pub instance: String,
    pub line: String,
    /// `o` (stdout) or `e` (stderr), then `:<part>` for one process of several, or `s:<name>` for a step.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub stream: String,
    /// Numbers the start of the instance this line belongs to.
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub run: i64,
    pub time: Timestamp,
}

/// One instance-state transition (Go `EventFrame`); the `events` op sends it as an instances frame.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventFrame {
    pub instance: InstanceView,
}

/// A module type the `lint` op could not check: its build could not be had (the registry unreachable, a download or
/// signature that failed), so its blocks were not read by it. Not a mistake in doze.hcl.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UncheckedView {
    /// The module type (`kafka`).
    #[serde(rename = "type")]
    pub ty: String,
    /// Why its build could not be had.
    pub why: String,
}

/// One `output` block as the daemon evaluated it (Rust daemon, additive: the `outputs` op). A sensitive output's value
/// is on the wire; what is shown of it is the client's to decide.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputView {
    pub name: String,
    pub value: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub sensitive: bool,
    /// The instances its value reads (`container.db.url`: `db`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<String>,
    /// Why there is no `value`: it has the address of an instance that another program answers at
    /// ([`super::instance::InstanceView::unreachable`]).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unreachable: String,
}

/// One change `apply` would make (Rust daemon, additive: the `plan` op).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChangeView {
    pub instance: String,
    /// `create`, `update` or `delete`.
    pub change: String,
    pub kind: String,
    pub name: String,
}

/// A builtin's sub-resource (Go `ResourceView`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResourceView {
    pub kind: String,
    pub name: String,
    pub status: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub info: BTreeMap<String, String>,
}

/// A builtin's data operation (Go `ActionView`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionView {
    pub id: String,
    pub label: String,
    pub kind: String,
    #[serde(skip_serializing_if = "is_false")]
    pub destructive: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub input_hint: String,
    /// Rust daemon, additive: a form's typed fields; with none the action takes `input_hint`'s one box.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<super::blocks::FieldView>,
}

impl Frame {
    /// The last frame on a connection, of a daemon that ends: it answered every request that it took, so one without an
    /// answer was never begun. It answers no request, and a client that does not know it drops it.
    pub fn leaving(why: &str) -> Frame {
        Frame {
            response: Some(Response {
                error: why.to_owned(),
                code: crate::fault::LEAVING.to_owned(),
                ..Response::default()
            }),
            ..Frame::default()
        }
    }

    /// Why the daemon leaves, if this is [`Frame::leaving`].
    pub fn leaves(&self) -> Option<&Response> {
        let r = self.response.as_ref().filter(|_| self.id == 0)?;
        (r.code == crate::fault::LEAVING).then_some(r)
    }

    /// The topic, if it is one this protocol knows.
    pub fn known_topic(&self) -> Option<crate::Topic> {
        crate::Topic::parse(&self.topic)
    }
}
