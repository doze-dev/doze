//! A fixture daemon's script: a file of JSON lines, one entry each, in the order they play.
//!
//! ```text
//! {"status":{"ok":true,"stack":"shop","instances":[…]}}    what `status` answers
//! {"hold":true}                                              keep subscriptions open after the frames have played
//! {"frame":{"topic":"instances","snapshot":true,…}}          a frame played to each subscriber that asked for its topic
//! {"wait_ms":50}                                             a pause between frames
//! {"log":{"instance":"api","line":"listening",…}}            a line an instance printed, for the `logs` op
//! {"admin_result":"purged 3 messages"}                       what `admin` answers
//! {"plan":[{"instance":"db","change":"create","kind":"database","name":"shop"}]}  what `plan` answers
//! {"fail":{"key":"wake api","error":"boom","code":"timeout"}} an op ("op" or "op target") that fails
//! {"verb_delay_ms":800}                                     how long each verb and data action takes to answer
//! {"answer":{"op":"value","instance":"db","panel":"t","key":"orders","response":{…}}}  a canned answer (blocks)
//! ```
//!
//! The scripts of the Go fixture hubs (shop, crash, modules, market, …) were captured from Go's own
//! `internal/control/fixture` and are in `testdata/go/scripts`.

use crate::{ChangeView, Frame, LogFrame, Response, codec};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

/// One line of a script.
#[allow(clippy::large_enum_variant)] // test fixtures, read once; boxing would cost every match on them
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entry {
    Status(Response),
    Hold(bool),
    Frame(Box<Frame>),
    WaitMs(u64),
    Log(LogFrame),
    AdminResult(String),
    Plan(Vec<ChangeView>),
    Fail(Fail),
    VerbDelayMs(u64),
    Answer(Answer),
    /// The doze the daemon says it runs in its hello.
    Build(crate::Build),
}

/// A canned answer to one block request (the Rust daemon's `value` and `children`, and an `admin` form): for `op` on
/// `instance`'s `panel`, where `key` is a value of the asked row (`value`), the folder (`children`)
/// (with `filter` and `cursor`) or the action (`admin`). Its response may be a refusal (`error`, `code`, `field`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub op: String,
    pub instance: String,
    pub panel: String,
    pub key: String,
    pub filter: String,
    pub cursor: String,
    pub response: Response,
}

/// An op that fails: `key` is `"op target"` or `"op"` (`"admin <action>"` for a data action).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fail {
    pub key: String,
    pub error: String,
    /// The fault kind sent with it (`not_found`, …); empty for plain `failed`.
    pub code: String,
}

/// One step a subscriber is played.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Frame(Box<Frame>),
    Wait(Duration),
}

/// A whole script.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Script {
    /// What `status` answers (and what verbs change, as a daemon would).
    pub status: Response,
    /// Keep a subscription open after the script has played, until it is cancelled or the daemon hangs up; without
    /// it the stream ends, which is what lets a test of a "follow" finish.
    pub hold: bool,
    pub steps: Vec<Step>,
    /// What each instance has printed.
    pub logs: Vec<LogFrame>,
    pub admin_result: String,
    /// What `plan` answers (the Rust daemon's op); each instance's changes, the target's alone when one is named.
    pub plan: Vec<ChangeView>,
    /// The shared containers `plan` says differ.
    pub differs: Vec<crate::DiffersView>,
    pub fail: Vec<Fail>,
    /// How long each verb (and data action) takes before it answers, as a real one takes a moment: so a page shows it
    /// busy.
    pub verb_delay: Duration,
    /// A verb that takes a moment holds up nothing else that is asked on its connection, as with a real daemon. Without it
    /// the answers come in the order of the requests.
    pub at_once: bool,
    /// Canned answers to block requests, the first that fits wins.
    pub answers: Vec<Answer>,
    /// The doze the daemon says it runs in its hello (`None`: a daemon that predates the field).
    pub build: Option<crate::Build>,
}

/// A script line that could not be read.
#[derive(Debug, thiserror::Error)]
#[error("{source_name}:{line}: {message}")]
pub struct ScriptError {
    pub source_name: String,
    pub line: usize,
    pub message: String,
}

impl Script {
    /// Reads a script from its text; `name` is for errors.
    pub fn parse(name: &str, text: &str) -> Result<Script, ScriptError> {
        let mut s = Script::default();
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            let entry: Entry = serde_json::from_str(line).map_err(|e| ScriptError {
                source_name: name.to_owned(),
                line: i + 1,
                message: e.to_string(),
            })?;
            s.add(entry);
        }
        Ok(s)
    }

    /// Reads a script file.
    pub fn load(path: &Path) -> Result<Script, ScriptError> {
        let name = path.display().to_string();
        let text = std::fs::read_to_string(path).map_err(|e| ScriptError {
            source_name: name.clone(),
            line: 0,
            message: e.to_string(),
        })?;
        Script::parse(&name, &text)
    }

    /// Adds one entry, as if it were the next line.
    pub fn add(&mut self, entry: Entry) {
        match entry {
            Entry::Status(r) => self.status = r,
            Entry::Hold(h) => self.hold = h,
            Entry::Frame(f) => self.steps.push(Step::Frame(f)),
            Entry::WaitMs(ms) => self.steps.push(Step::Wait(Duration::from_millis(ms))),
            Entry::Log(l) => self.logs.push(l),
            Entry::AdminResult(r) => self.admin_result = r,
            Entry::Plan(p) => self.plan = p,
            Entry::Fail(f) => self.fail.push(f),
            Entry::VerbDelayMs(ms) => self.verb_delay = Duration::from_millis(ms),
            Entry::Answer(a) => self.answers.push(a),
            Entry::Build(b) => self.build = Some(b),
        }
    }

    /// The script as a file, one entry per line.
    pub fn to_text(&self) -> String {
        let mut entries = vec![Entry::Status(self.status.clone())];
        entries.extend(self.hold.then_some(Entry::Hold(true)));
        entries.extend(
            (!self.admin_result.is_empty()).then(|| Entry::AdminResult(self.admin_result.clone())),
        );
        entries.extend((!self.plan.is_empty()).then(|| Entry::Plan(self.plan.clone())));
        entries.extend(self.fail.iter().cloned().map(Entry::Fail));
        entries.extend((!self.verb_delay.is_zero()).then(|| {
            Entry::VerbDelayMs(u64::try_from(self.verb_delay.as_millis()).unwrap_or(u64::MAX))
        }));
        entries.extend(self.answers.iter().cloned().map(Entry::Answer));
        entries.extend(self.build.clone().map(Entry::Build));
        entries.extend(self.steps.iter().map(|s| match s {
            Step::Frame(f) => Entry::Frame(f.clone()),
            Step::Wait(d) => Entry::WaitMs(u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
        }));
        entries.extend(self.logs.iter().cloned().map(Entry::Log));
        entries
            .iter()
            .filter_map(|e| codec::encode(e).ok())
            .map(|l| String::from_utf8_lossy(&l).into_owned())
            .collect()
    }

    /// The canned answer for a block request, if one fits.
    pub(crate) fn answer(&self, req: &crate::Request) -> Option<&Answer> {
        self.answers.iter().find(|a| {
            let key = match req.op.as_str() {
                "value" => a.key.is_empty() || req.row.values().any(|v| *v == a.key),
                "children" => {
                    a.key == req.parent && a.filter == req.filter && a.cursor == req.cursor
                }
                _ => a.key == req.action,
            };
            a.op == req.op
                && a.instance == req.db
                && (a.panel.is_empty() || a.panel == req.panel)
                && key
        })
    }

    /// The failure scripted for `op` on `target`, if any.
    pub(crate) fn failure(&self, op: &str, target: &str) -> Option<&Fail> {
        let exact = format!("{op} {target}");
        self.fail
            .iter()
            .find(|f| f.key == exact)
            .or_else(|| self.fail.iter().find(|f| f.key == op))
    }
}
