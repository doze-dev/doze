//! A first start that was not finished. A database image sets itself up only while its volume is empty: cut off in the
//! middle (a stop, a crash, a mistake in a person's own script) it leaves files behind, takes them for a whole database the
//! next time, and is ready without its user, its database, or a part of the scripts. So nothing starts on such a volume by
//! itself. Nothing of it is deleted by itself either: doze cannot know that no person's data is in it
//! (docs/decisions.md), so a person says what becomes of it.
//!
//! How far the first start of a volume came (`Came`) is in the record beside it (`first_start.rs`):
//!
//! | The volume                                           | It is                | The next start                           |
//! |------------------------------------------------------|----------------------|------------------------------------------|
//! | made by doze, nothing started on it                  | `Came::New`        | goes on                                  |
//! | a program is about to be started on it               | `Came::Begun`      | looks into it, once that program has ended |
//! | looked into: as the image has it, folders aside      | `Came::New`        | goes on                                  |
//! | looked into: written, and the image sets itself up   | `Came::Half`       | is refused, with the ways out            |
//! | looked into: written, and the image does not         | `Came::New`        | goes on, and is warned of                |
//! | a person said to use it as it is                     | `Came::AsItIs`     | goes on, until a reset                   |
//! | of an older doze or a newer, or not made by doze     | `Came::Unknown`    | goes on                                  |
//! | the run that began was ready, or answered a client   | settled              | goes on                                  |
//!
//! What the image does with the volume (`Keeps`) is asked of the image before the first start: whether it declares it as its
//! own data (`VOLUME`), and whether it has the folder for scripts that run on a first start alone (`SCRIPTS`), as images
//! have that set something up once. doze knows no image by name. Of a volume that is not its data nothing is ever said. A
//! program that still runs is never refused: it is taken up, and waited for.
//!
//! doze can miss that a first start was finished: a `ready` check that asks for the wrong thing never passes, a daemon can
//! be killed meanwhile, and a person can start the container without doze. A person's data may be in such a volume, so it is
//! told in other words, and a reset is the last way out that is named (`Cut::whole`).

use super::Want;
use super::request::is_shared;
use serde::{Deserialize, Serialize};

/// Why doze may miss that a first start was finished ([`Mark::missed`]).
pub(super) const LATE: &str = "its ready check did not pass in time";
pub(super) const OPEN: &str = "its port listened, but its ready check had not passed";
pub(super) const SHUT: &str = "its ready check passed, but nothing outside it could reach its port";
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) const UNSEEN: &str =
    "its ready check passed, and nothing else shows whether its set-up was over";
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) const ALONE: &str = "doze's daemon was killed while it ran";
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) const OUTSIDE: &str = "it was started without doze too";

/// Where an image has the scripts that run on its first start, and on no later one.
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) const SCRIPTS: &str = "/docker-entrypoint-initdb.d";

/// What the image does with a volume.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Keeps {
    /// It is not at, under or above a path that the image declares as its data.
    Elsewhere,
    /// Its data; also when the image could not be asked.
    #[default]
    Own,
    /// Its data, which it sets up on the first start alone.
    SetsUp,
}

/// How far the first start on a volume came.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Came {
    #[default]
    #[serde(skip)]
    Unknown,
    New,
    Begun,
    Half(Cut),
    AsItIs,
}

/// How a first start ended before it was ready.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Cut {
    /// In words that go on after "its first start was not finished: ". Never what its program said: a password can be in
    /// that, and this is kept, shown and sent.
    pub(super) how: String,
    /// It ended by itself, so its log says why.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) failed: bool,
    /// doze did not see all of it: it may have been finished, and used.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) whole: bool,
}

impl Came {
    pub(super) fn json(&self) -> Option<serde_json::Value> {
        match self {
            Came::Unknown => None,
            came => serde_json::to_value(came).ok(),
        }
    }

    /// A word that this version does not know says nothing.
    pub(super) fn read(said: Option<&serde_json::Value>) -> Came {
        let known = said.and_then(|v| serde_json::from_value(v.clone()).ok());
        known.unwrap_or_default()
    }

    pub(super) fn is_half(&self) -> bool {
        matches!(self, Came::Half(_))
    }

    /// A program is about to be started on it.
    pub(super) fn begins(self) -> Came {
        match self {
            Came::New => Came::Begun,
            came => came,
        }
    }

    /// Of a copy that was put into another volume: what was not finished is not, there.
    /// `missed`: as [`Mark::missed`].
    pub(super) fn restored(self, keeps: Keeps, missed: &str) -> Came {
        match self {
            Came::Begun if keeps == Keeps::SetsUp => Came::Half(Cut {
                how: "it was copied before that".into(),
                failed: false,
                whole: !missed.is_empty(),
            }),
            came => came,
        }
    }

    /// What a look into it says it is, once nothing runs on it.
    pub(super) fn looked(self, keeps: Keeps, written: bool, cut: &Cut) -> Came {
        match (self, keeps, written) {
            (Came::Begun, Keeps::SetsUp, true) => Came::Half(cut.clone()),
            (Came::Begun, ..) => Came::New,
            (came, ..) => came,
        }
    }
}

/// One volume, as it is noted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Mark {
    pub(super) volume: String,
    /// The word on the volume that the note is of.
    pub(super) id: String,
    pub(super) settled: bool,
    pub(super) came: Came,
    pub(super) keeps: Keeps,
    /// The run of the container that its first start was; empty: not known.
    pub(super) run: String,
    /// Why doze may have missed that its first start was finished; empty: it did not.
    pub(super) missed: String,
    /// The ports beside its `port` that it was seen to listen on for others in that run, once nothing but its `port` was
    /// missing (`port_meant.rs`).
    pub(super) opened: Vec<u16>,
    /// The ports its image says that it serves on, as it was asked before its first start (`no_port.rs`).
    pub(super) exposes: Vec<u16>,
    /// Its block runs another program than its image does, which sets nothing up (`no_port.rs`).
    pub(super) another: bool,
}

impl Mark {
    /// Whether its first start was finished if its port is `port`, which a corrected block says now; `is_check`: that port
    /// is all its check looks at.
    pub(super) fn was_open(&self, port: u16, is_check: bool) -> bool {
        let sets_up = !self.settled && self.keeps == Keeps::SetsUp && !self.run.is_empty();
        let whole = match &self.came {
            Came::Begun => true,
            Came::Half(cut) => cut.whole,
            _ => false,
        };
        sets_up && whole && self.opened.contains(&port) && (is_check || self.missed == SHUT)
    }
}

/// What a start does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Judged {
    /// It goes on as any other.
    Goes,
    /// These volumes are to be looked into first.
    Looks(Vec<String>),
    /// It is refused; these are half made.
    Refused(Vec<String>, Cut),
}

/// What a start on volumes noted so does; `runs`: the container's program does, asleep it does not.
pub(super) fn judged(marks: &[Mark], runs: bool) -> Judged {
    if runs {
        return Judged::Goes;
    }
    let open = || marks.iter().filter(|m| !m.settled);
    let names = |of: fn(&Came) -> bool| -> Vec<String> {
        let its = open().filter(|m| of(&m.came));
        its.map(|m| m.volume.clone()).collect()
    };
    let cuts = open().filter_map(|m| match &m.came {
        Came::Half(cut) => Some(cut),
        _ => None,
    });
    // One that may be whole decides how all of them are told.
    if let Some(cut) = cuts.max_by_key(|cut| cut.whole).cloned() {
        return Judged::Refused(names(Came::is_half), cut);
    }
    // It was ready once on what it has, or a person says that it is good.
    if marks.iter().any(|m| m.settled || m.came == Came::AsItIs) {
        return Judged::Goes;
    }
    let looks = open().filter(|m| m.came == Came::Begun && m.keeps != Keeps::Elsewhere);
    match looks.map(|m| m.volume.clone()).collect::<Vec<_>>() {
        none if none.is_empty() => Judged::Goes,
        begun => Judged::Looks(begun),
    }
}

/// A program began to set one of them up, and is not known to have finished.
pub(super) fn sets_up(marks: &[Mark]) -> bool {
    let its = |m: &Mark| !m.settled && m.came == Came::Begun && m.keeps == Keeps::SetsUp;
    marks.iter().any(its)
}

/// The program of its image sets one of them up.
pub(super) fn is_at_work(marks: &[Mark]) -> bool {
    let its = |m: &Mark| !m.another && sets_up(std::slice::from_ref(m));
    marks.iter().any(its)
}

/// What a backup does with volumes noted so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Copies {
    AsAny,
    /// Its first start runs, and sets it up: it is not cut, and what is there is no whole.
    Waits,
    /// Its first start was not finished: only when it is named.
    Named,
}

/// Once what was begun and ended is looked into ([`judged`]).
pub(super) fn copied(marks: &[Mark], runs: bool) -> Copies {
    let half = marks.iter().any(|m| !m.settled && m.came.is_half());
    let sets_up = |begun: &[String]| {
        let its = |m: &&Mark| m.keeps == Keeps::SetsUp && begun.contains(&m.volume);
        marks.iter().any(|m| its(&m))
    };
    match judged(marks, false) {
        _ if half => Copies::Named,
        Judged::Looks(begun) if sets_up(&begun) && runs => Copies::Waits,
        Judged::Looks(begun) if sets_up(&begun) => Copies::Named,
        _ => Copies::AsAny,
    }
}

/// The start of what is said, once, of a first start that ended on data that the image does not set up by scripts.
const GOES_ON: &str =
    " was stopped before it was ready the first time, and starts again on what is in its volume";

/// Whether `line` of the daemon's log is that ([`Unfinished::goes_on`]).
#[must_use]
pub fn is_warning(line: &str) -> bool {
    line.contains(GOES_ON)
}

const WAS_NOT: &str = " was not finished: ";
const NOT_SEEN: &str = " was not seen to finish: ";
const FIRST: &str = "the first start of ";

/// Whether `why`, why something did not start, is that a first start was not finished ([`Unfinished::refusal`]).
#[must_use]
pub fn is_refusal(why: &str) -> bool {
    // What a program printed is on a later line.
    let first = why.lines().next().unwrap_or_default();
    let after = first.split_once(FIRST).map(|(_, rest)| rest);
    after.is_some_and(|rest| rest.contains(WAS_NOT) || rest.contains(NOT_SEEN))
}

/// Whether `happened` ([`Unfinished::happened`]) is of one that may be whole: a copy of all there is has it too.
#[must_use]
pub fn may_be_whole(happened: &str) -> bool {
    happened.contains(NOT_SEEN)
}

/// How a person is told, everywhere in the same words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unfinished {
    pub(super) block: String,
    pub(super) shared: bool,
    pub(super) volumes: Vec<String>,
    pub(super) cut: Cut,
}

impl Unfinished {
    pub(super) fn of(want: &Want, volumes: Vec<String>, cut: Cut) -> Unfinished {
        Unfinished {
            block: want.block.clone(),
            shared: is_shared(&want.stack),
            volumes,
            cut,
        }
    }

    /// The command that starts it empty.
    #[must_use]
    pub fn reset(&self) -> String {
        match self.shared {
            true => format!("doze containers reset {}", self.block),
            false => format!("doze reset {}", self.block),
        }
    }

    /// What is said when it starts all the same. The data need not be broken, and no word says so.
    #[must_use]
    pub fn goes_on(&self) -> String {
        let (block, reset) = (&self.block, self.reset());
        format!(
            "{block}{GOES_ON}; `{reset}` begins with an empty volume, and deletes what is in it"
        )
    }

    /// The block it is of.
    #[must_use]
    pub fn block(&self) -> &str {
        &self.block
    }

    /// What happened, in one sentence.
    #[must_use]
    pub fn happened(&self) -> String {
        let how = match self.cut.whole {
            true => NOT_SEEN,
            false => WAS_NOT,
        };
        format!("{FIRST}{}{how}{}", self.block, self.cut.how)
    }

    /// It was finished, or cut in the middle of its scripts, and nothing tells which: its check passed and nobody could reach
    /// it, or nobody can tell whether they could, or nobody saw how it went.
    fn is_either(&self) -> bool {
        self.cut.whole && matches!(self.cut.how.as_str(), SHUT | UNSEEN | ALONE)
    }

    /// What is there now, and why nothing starts on it.
    #[must_use]
    pub fn there(&self) -> String {
        let volume = match self.volumes.as_slice() {
            [_] => "its volume",
            _ => "its volumes",
        };
        let is = match self.cut.whole {
            true if self.is_either() => {
                "may be whole, with data in it, or only partly set up".to_owned()
            }
            true => "may be whole, with data in it".to_owned(),
            false => format!(
                "may be only partly set up, and {} would take that for all of it",
                self.block
            ),
        };
        // Whoever finds the mistake in the check mends it, and tries again.
        let mended = match self.cut.how.as_str() {
            LATE | OPEN => {
                ". Correcting the `ready` line does not change this: say once what becomes of it"
            }
            _ => "",
        };
        format!(
            "{volume} {} {is}. Nothing was started or deleted{mended}",
            self.volumes.join(", ")
        )
    }

    /// The ways out.
    #[must_use]
    pub fn ways(&self) -> String {
        let (block, reset) = (&self.block, self.reset());
        // A shared one has another name in each project's doze.hcl.
        let (its, there) = match self.shared {
            true => (
                "<name>",
                "in a project that uses it, with the name it has there, ",
            ),
            false => (block.as_str(), ""),
        };
        let as_is = format!("`doze up --as-is {its}` uses it as it is");
        let copy = format!("`doze backup {its}` keeps a copy");
        if self.is_either() {
            let logs = match self.shared {
                false => format!("`doze logs {block}` shows"),
                true => "`doze logs <name>` in a project that uses it shows".to_owned(),
            };
            return format!(
                "{there}{copy}; {logs} whether its set-up was over, and then {as_is}; if it was not, or nothing in it is wanted, `{reset}` deletes it and begins again"
            );
        }
        if self.cut.whole {
            return format!(
                "{there}{copy}, and {as_is}; only if nothing in it is wanted, `{reset}` deletes it and begins again"
            );
        }
        if !self.cut.failed {
            return format!(
                "{there}{copy}, and {as_is}; `{reset}` deletes what is there and begins again"
            );
        }
        let after = match self.shared {
            false => format!("`doze logs {block}` says why; after correcting that, "),
            true => {
                "`doze logs <name>` in a project that uses it says why; after correcting that, "
                    .to_owned()
            }
        };
        format!(
            "{after}`{reset}` deletes what is there and begins again; {there}{copy} first, and {as_is}"
        )
    }

    /// All of it, a line each. What to do comes second, where a client looks for it.
    #[must_use]
    pub fn refusal(&self) -> String {
        format!(
            "{}\nfix: {}\n{}",
            self.happened(),
            self.ways(),
            self.there()
        )
    }
}

#[cfg(test)]
#[path = "unfinished_tests.rs"]
mod tests;
