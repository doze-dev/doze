//! What the CLI says when something stops it (every message knows whose problem it is). A diagnostic has a
//! stable code, one sentence, the span when the problem is in a file, notes, and the fix: the command or change that
//! solves it. Never a library's error on its own.

pub mod ids;
pub mod snippet;

use crate::exit::Exit;
use crate::paint::Paint;
pub use ids::Id;
use serde::Serialize;
pub use snippet::Span;

/// One problem, in the reader's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub id: Id,
    pub message: String,
    pub span: Option<Box<Span>>,
    pub notes: Vec<String>,
    pub fix: Option<String>,
    /// Further problems found in the same pass (a config with three mistakes says all three), drawn after this one.
    pub more: Option<Box<More>>,
}

/// What a diagnostic has beside its own words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct More {
    /// Further problems of the same pass.
    pub problems: Vec<Diagnostic>,
    /// The shared containers that other projects use with other settings (`--json`: what a program asks about).
    pub differs: Vec<doze_control::DiffersView>,
    /// What a start would do to data that a person has to agree to, a sentence each (the same).
    pub data_asks: Vec<String>,
    /// The data that this project had where its folder was before, when nobody said yet what becomes of it (the same).
    pub old_folder: Option<OldFolder>,
    /// What is known of each block after a stop that did not end everything (the same).
    pub blocks: Vec<doze_daemon::after_stop::Block>,
}

/// `error.old_folder`: a program asks a person which it is, and starts with `--take-data` or `--start-empty`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OldFolder {
    /// Where the project was.
    pub folder: String,
    /// The name its stack had there.
    pub stack: String,
    /// Where its data is.
    pub state: String,
    /// The blocks that keep something there.
    pub blocks: Vec<String>,
    /// `false`: it may be another project's.
    pub sure: bool,
    /// It was this project's, and another folder that is in the old place now uses it: taken over, that one is without it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub used: bool,
    /// The folder that its path led to when it ran, where that was another one than now and its name is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub led_to: Option<String>,
    /// What is said of each other state folder with files in it: then none is taken without its name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<String>,
    /// Its containers go on with the data that they have, whatever is chosen: that is not there, but in the containers engine
    /// under the stack's name.
    pub containers_stay: bool,
    /// The name that its containers keep their data under, when the stack has another now: `--take-data` writes it in
    /// doze.hcl as the stack's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub writes_stack: Option<String>,
}

impl Diagnostic {
    pub fn new(id: Id, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            id,
            // A path a message quotes never shows Windows' verbatim prefix.
            message: doze_os::fs::shown_text(&message.into()),
            span: None,
            notes: Vec::new(),
            fix: None,
            more: None,
        }
    }

    pub fn fix(mut self, fix: impl Into<String>) -> Diagnostic {
        self.fix = Some(doze_os::fs::shown_text(&fix.into()));
        self
    }

    pub fn note(mut self, note: impl Into<String>) -> Diagnostic {
        self.notes.push(note.into());
        self
    }

    /// `error.blocks`.
    pub(crate) fn blocks(mut self, blocks: Vec<doze_daemon::after_stop::Block>) -> Diagnostic {
        self.more.get_or_insert_default().blocks = blocks;
        self
    }

    pub fn span(mut self, span: Span) -> Diagnostic {
        self.span = Some(Box::new(span));
        self
    }

    pub fn exit(&self) -> Exit {
        self.id.exit
    }

    /// The lines a person reads, on stderr.
    pub(crate) fn render(&self, p: Paint) -> String {
        let head = if self.id.exit == Exit::Partial {
            p.warn("!").into_owned()
        } else {
            format!("{}", p.fail(&format!("error[{}]:", self.id.code)))
        };
        let mut out = format!("{head} {}\n", p.bold(&self.message));
        match &self.span {
            Some(span) => {
                for line in span.draw(&self.notes) {
                    out.push_str(&p.dim(&line));
                    out.push('\n');
                }
            }
            None => {
                for n in &self.notes {
                    out.push_str(&format!("  {n}\n"));
                }
            }
        }
        // The further problems of the same pass, then the one next step for the group.
        for d in self.more.iter().flat_map(|m| &m.problems) {
            out.push_str(&d.render(p));
        }
        if let Some(fix) = &self.fix {
            // Of a fix in steps each has a line, under the first.
            for (n, step) in fix.lines().enumerate() {
                let lead = if n == 0 { p.dim("fix:") } else { "    ".into() };
                out.push_str(&format!("  {lead} {}\n", p.cmd(step)));
            }
        }
        out
    }

    /// The envelope's `error`: the published fields (`code`, `message`, `exit`) and the added ones.
    pub(crate) fn json(&self) -> ErrorBody<'_> {
        ErrorBody {
            code: self.id.exit.kind(),
            message: &self.message,
            exit: self.id.exit.code(),
            id: self.id.code,
            span: self.span.as_deref(),
            notes: &self.notes,
            fix: self.fix.as_deref(),
            more: self
                .more
                .iter()
                .flat_map(|m| &m.problems)
                .map(Diagnostic::json)
                .collect(),
            differs: self.more.as_ref().map_or(&[], |m| &m.differs),
            data_asks: self.more.as_ref().map_or(&[], |m| &m.data_asks),
            old_folder: self.more.as_ref().and_then(|m| m.old_folder.as_ref()),
            blocks: self.more.as_ref().map_or(&[], |m| &m.blocks),
        }
    }
}

/// `error` in the `doze/v1` envelope. The first three fields are Go's and keep their meaning.
#[derive(Debug, Serialize)]
pub(crate) struct ErrorBody<'a> {
    code: &'static str,
    message: &'a str,
    exit: u8,
    id: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    span: Option<&'a Span>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    notes: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    fix: Option<&'a str>,
    /// The other problems of the same pass (absent when there is one).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    more: Vec<ErrorBody<'a>>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    differs: &'a [doze_control::DiffersView],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    data_asks: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    old_folder: Option<&'a OldFolder>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    blocks: &'a [doze_daemon::after_stop::Block],
}

#[cfg(test)]
mod fix_tests {
    use super::*;

    #[test]
    fn a_fix_in_steps_has_each_under_the_first() {
        let d = Diagnostic::new(ids::USAGE, "no").fix("one\ntwo");
        assert!(
            d.render(Paint::new(false))
                .ends_with("  fix: one\n       two\n")
        );
    }
}
