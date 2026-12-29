//! A first start that was not finished. A database image sets itself up only while its volume is empty: cut off in the
//! middle (a stop, a crash, a mistake in a person's own script) it leaves files behind, takes them for a whole database the
//! next time, and is ready without its user, its database, or a part of the scripts. So nothing starts on such a volume by
//! itself. Nothing of it is deleted by itself either: doze cannot know that no person's data is in it
//! (docs/decisions.md), so a person says what becomes of it.
//!
//! How far the first start of a volume came ([`Came`]) is in the record beside it (`first_start.rs`):
//!
//! | The volume                                           | It is                | The next start                           |
//! |------------------------------------------------------|----------------------|------------------------------------------|
//! | made by doze, nothing started on it                  | [`Came::New`]        | goes on                                  |
//! | a program is about to be started on it               | [`Came::Begun`]      | looks into it, once that program has ended |
//! | looked into: as the image has it, folders aside      | [`Came::New`]        | goes on                                  |
//! | looked into: written, and the image sets itself up   | [`Came::Half`]       | is refused, with the ways out            |
//! | looked into: written, and the image does not         | [`Came::New`]        | goes on, and is warned of                |
//! | a person said to use it as it is                     | [`Came::AsItIs`]     | goes on, until a reset                   |
//! | of an older doze, or not made by doze                | [`Came::Unknown`]    | goes on                                  |
//! | the program was ready on it                          | settled              | goes on                                  |
//!
//! What the image does with the volume ([`Keeps`]) is asked of the image before the first start: whether it declares it as its
//! own data (`VOLUME`), and whether it has the folder for scripts that run on a first start alone ([`SCRIPTS`]), as images
//! have that set something up once. doze knows no image by name. Of a volume that is not its data nothing is ever said. A
//! program that still runs is never refused: it is taken up, and waited for.

use super::Want;
use super::request::is_shared;
use serde::{Deserialize, Serialize};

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
    /// In words that go on after "its first start was not finished: ".
    pub(super) how: String,
    /// What its program said last, when it ended by itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) said: Vec<String>,
}

impl Came {
    pub(super) fn json(&self) -> Option<serde_json::Value> {
        match self {
            Came::Unknown => None,
            came => serde_json::to_value(came).ok(),
        }
    }

    /// `None`: it is there and does not read.
    pub(super) fn read(said: Option<&serde_json::Value>) -> Option<Came> {
        match said {
            None => Some(Came::Unknown),
            Some(v) => serde_json::from_value(v.clone()).ok(),
        }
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
    pub(super) fn restored(self, keeps: Keeps) -> Came {
        match self {
            Came::Begun if keeps == Keeps::SetsUp => Came::Half(Cut {
                how: "it was copied before that".into(),
                said: Vec::new(),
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
    let cut = open().find_map(|m| match &m.came {
        Came::Half(cut) => Some(cut.clone()),
        _ => None,
    });
    if let Some(cut) = cut {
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
const FIRST: &str = "the first start of ";

/// Whether `why`, why something did not start, is that a first start was not finished ([`Unfinished::refusal`]).
#[must_use]
pub fn is_refusal(why: &str) -> bool {
    // What a program printed is on a later line.
    let first = why.lines().next().unwrap_or_default();
    let after = first.split_once(FIRST).map(|(_, rest)| rest);
    after.is_some_and(|rest| rest.contains(WAS_NOT))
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
        format!("{FIRST}{}{WAS_NOT}{}", self.block, self.cut.how)
    }

    /// The last its program said, a line each.
    #[must_use]
    pub fn said(&self) -> &[String] {
        &self.cut.said
    }

    /// What is there now, and why nothing starts on it.
    #[must_use]
    pub fn there(&self) -> String {
        let (volume, is) = match self.volumes.as_slice() {
            [_] => ("its volume", "is"),
            _ => ("its volumes", "are"),
        };
        format!(
            "{volume} {} {is} only partly set up, and {} would take that for all of it. Nothing was started or deleted",
            self.volumes.join(", "),
            self.block
        )
    }

    /// The ways out.
    #[must_use]
    pub fn ways(&self) -> String {
        let (block, reset) = (&self.block, self.reset());
        let after = match self.cut.said.is_empty() {
            true => "",
            false => "after correcting that, ",
        };
        let others = match self.shared {
            // It has another name in each project's doze.hcl.
            true => "in a project that uses it, with the name it has there, `doze backup <name>` keeps a copy first and `doze up --as-is <name>`".to_owned(),
            false => format!(
                "`doze backup {block}` keeps a copy first; `doze up --as-is {block}`"
            ),
        };
        format!(
            "{after}`{reset}` deletes what is there and begins again; {others} uses it as it is"
        )
    }

    /// All of it, a line each. What to do comes second, where a client looks for it.
    #[must_use]
    pub fn refusal(&self) -> String {
        let mut out = format!("{}\nfix: {}", self.happened(), self.ways());
        for line in self.said() {
            out.push_str("\nit said: ");
            out.push_str(line);
        }
        format!("{out}\n{}", self.there())
    }
}

#[cfg(test)]
#[path = "unfinished_tests.rs"]
mod tests;
