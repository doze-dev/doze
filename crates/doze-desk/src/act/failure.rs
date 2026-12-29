//! A stack action that did not work (Go `view.StackFailure`, `FailureOf`): what was tried, the lines it printed, and
//! what went wrong in one sentence. A mistake in doze.hcl becomes the file, the line and what to write; anything else,
//! its most telling line. It stays on the stack's page until dismissed or tried again.

use std::path::Path;
use std::time::SystemTime;

use super::old_folder::OldFolder;
use super::stack::StackAction;
use crate::overview::{ConfigError, config_error_in, on_file, read_text};
use crate::shared::Differs;

/// How many printed lines are kept.
pub const LINES_KEPT: usize = 40;

/// A stack action that did not work.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Failure {
    /// "Couldn't start shop".
    pub what: String,
    /// What it printed, the last [`LINES_KEPT`].
    pub lines: Vec<String>,
    /// What went wrong, in one sentence.
    pub problem: String,
    /// Set when it is a mistake in doze.hcl.
    pub config: Option<Box<ConfigError>>,
    /// Set when it is refused because other stacks use a shared container with other settings: which, and what was
    /// asked, which can be asked again with the change allowed.
    pub differs: Option<Box<(Vec<Differs>, StackAction)>>,
    /// Set when it is refused for what it would do to data that is there: what was said of each, and what was asked.
    pub leaves: Option<Box<(Vec<String>, StackAction)>>,
    /// Set when it is refused until a person says whether it starts with the data of its old folder.
    pub old_folder: Option<Box<(OldFolder, StackAction)>>,
    /// What doze said beside it.
    pub advice: Box<Advice>,
    /// It was refused before anything was done: a stack that ran runs on.
    pub kept: bool,
    /// It is a stop, and something of the stack may still run ([`Failure::not_all_stopped`]).
    pub leaves_some: bool,
    /// When it was, in seconds since 1970: small, as this is the error of many functions.
    pub at: u32,
}

/// What an error of doze's says beside its message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Advice {
    /// How things are, and how they were left.
    pub notes: Vec<String>,
    /// What to do about it; empty when it says nothing.
    pub fix: String,
}

impl Failure {
    /// It is a stop that left something of the stack `name` running, its daemon gone.
    #[must_use]
    pub fn not_all_stopped(self, name: &str) -> Failure {
        Failure {
            what: format!("{name} is {}", crate::library::NOT_ALL_STOPPED),
            leaves_some: true,
            ..self
        }
    }

    /// The line said and kept among the recent ones: "Couldn't start shop: doze.hcl line 3, Unsupported block type".
    pub fn said(&self) -> String {
        let said = match &self.config {
            Some(c) if c.line > 0 => {
                format!("{}: doze.hcl line {}, {}", self.what, c.line, self.problem)
            }
            _ => format!("{}: {}", self.what, self.problem),
        };
        if self.kept {
            format!("{said}; nothing was stopped")
        } else {
            said
        }
    }

    /// The banner's line under "Couldn't start shop": what went wrong, or which line of the file `name` has a mistake,
    /// and what became of the stack.
    pub fn explained(&self, name: &str) -> String {
        match &self.config {
            Some(c) if self.kept => format!(
                "{}. Nothing was stopped: the stack runs on as it was. Fix it in your editor, then restart again.",
                c.problem()
            ),
            None if self.kept => format!(
                "{}. Nothing was stopped: the stack runs on as it was.",
                self.problem.trim_end_matches('.')
            ),
            Some(c) if c.line > 0 => format!(
                "{name} has a mistake on line {}. Fix it in your editor, then try again; nothing was started.",
                c.line
            ),
            Some(_) => format!(
                "{name} has a mistake. Fix it in your editor, then try again; nothing was started."
            ),
            None => self.problem.clone(),
        }
    }
}

impl Failure {
    /// With what doze said beside the error; a mistake in doze.hcl says its own.
    #[must_use]
    pub fn beside(mut self, advice: Advice) -> Failure {
        if self.config.is_none() {
            self.lines
                .extend(advice.notes.iter().map(|n| format!("  {n}")));
            if !advice.fix.is_empty() {
                self.lines.push(format!("  fix: {}", advice.fix));
            }
            self.advice = Box::new(advice);
        }
        self
    }

    /// `action` refused until it is said whether it starts with the data that the project had in another folder.
    pub fn moved(self, old: OldFolder, action: &StackAction) -> Failure {
        Failure {
            problem: old.problem(),
            advice: Box::default(),
            old_folder: Some(Box::new((old, action.clone()))),
            ..self
        }
    }

    /// `action` refused for what it would do to data that is there.
    pub fn leaving(self, leaves: Vec<String>, action: &StackAction) -> Failure {
        Failure {
            problem: format!("{}.", leaves.join(". ")),
            // The question over it is what to do.
            advice: Box::default(),
            leaves: Some(Box::new((leaves, action.clone()))),
            ..self
        }
    }

    /// `action` on `stack` refused for `differs`: the sentence says who uses each and what differs, and the ways out.
    pub fn refused(self, differs: Vec<Differs>, stack: &str, action: &StackAction) -> Failure {
        let said: Vec<String> = differs
            .iter()
            .map(|d| format!("{} · {}", d.refusal(), d.ways_out(stack)))
            .collect();
        Failure {
            problem: said.join(" "),
            // The sentence has both ways out.
            advice: Box::default(),
            differs: Some(Box::new((differs, action.clone()))),
            ..self
        }
    }
}

// fuzz:parser fuzz_envelope
/// Reads what a stack action in `dir` printed when it failed.
pub fn failure_of(what: &str, dir: &Path, out: &str) -> Failure {
    let out = out.trim();
    let mut lines: Vec<String> = out.split('\n').map(str::to_owned).collect();
    if lines.len() > LINES_KEPT {
        lines.drain(..lines.len() - LINES_KEPT);
    }
    let mut f = Failure {
        what: what.to_owned(),
        lines,
        ..Failure::default()
    };
    if on_file(out).is_some() || out.contains("config has a mistake") {
        let now = SystemTime::now();
        let mut c = config_error_in(&dir.join("doze.hcl"), out, (None, now), &read_text);
        c.text.clear();
        f.problem.clone_from(&c.summary);
        f.config = Some(Box::new(c));
        return f;
    }
    // The telling line: the first that says error, else the last with words.
    let telling = out.split('\n').map(str::trim).find(|l| {
        let low = l.to_ascii_lowercase();
        low.starts_with("error") || low.contains("failed")
    });
    f.problem = match telling {
        Some(l) => l
            .strip_prefix("Error:")
            .or_else(|| l.strip_prefix("error:"))
            .unwrap_or(l)
            .trim()
            .to_owned(),
        None => out
            .split('\n')
            .map(str::trim)
            .rfind(|l| !l.is_empty())
            .unwrap_or_default()
            .to_owned(),
    };
    f
}

#[cfg(test)]
mod tests {
    use super::{Failure, failure_of};
    use std::path::Path;

    #[test]
    fn the_telling_line_or_the_last() {
        let f = failure_of(
            "Couldn't start shop",
            Path::new("/nowhere"),
            "starting db…\nError: port 5432 is taken\nbye",
        );
        assert_eq!(f.problem, "port 5432 is taken");
        assert_eq!(f.lines.len(), 3);
        assert_eq!(f.said(), "Couldn't start shop: port 5432 is taken");
        let g = failure_of(
            "Couldn't stop shop",
            Path::new("/nowhere"),
            "doze: this is a fixture; shop cannot really stop here\n",
        );
        assert_eq!(
            g.problem,
            "doze: this is a fixture; shop cannot really stop here"
        );
    }

    #[test]
    fn a_config_mistake_names_the_line() {
        let dir = tempfile::tempdir().unwrap_or_else(|_| unreachable!());
        let f = failure_of(
            "Couldn't start shop",
            dir.path(),
            "Error: Unsupported block type\n\n  on doze.hcl line 3:\n   3: servce \"x\" {\n\nBlocks of type \"servce\" are not expected here.",
        );
        let c = f.config.as_ref().map(|c| (c.line, c.summary.clone()));
        assert_eq!(c, Some((3, "Unsupported block type".into())));
        assert_eq!(
            f.said(),
            "Couldn't start shop: doze.hcl line 3, Unsupported block type"
        );
    }

    /// A restart refused before `down`: the banner says what is wrong, and that the stack was left as it was.
    #[test]
    fn a_refusal_that_stopped_nothing_says_so() {
        let refused = |out: &str| Failure {
            kept: true,
            ..failure_of("Couldn't restart shop", Path::new("/nowhere"), out)
        };
        assert_eq!(
            refused("Error: port conflict: a and b").explained("doze.hcl"),
            "port conflict: a and b. Nothing was stopped: the stack runs on as it was."
        );
        assert_eq!(
            refused("Error: Unsupported block type\n  on doze.hcl line 3").explained("doze.hcl"),
            "doze.hcl line 3: Unsupported block type. Nothing was stopped: the stack runs on as it was. Fix it in your editor, then restart again."
        );
    }

    /// A refusal that only a terminal can answer: whose it is, that nothing was done, and what to do are all told.
    #[test]
    fn a_refusal_keeps_what_doze_said_beside_it() {
        let env = serde_json::json!({"ok": false, "error": {
            "code": "needs_confirmation",
            "message": "shop-db is not taken: it is used by a project with the same stack name",
            "notes": ["shop's folder /code/market has no doze.hcl now", "nothing was stopped or started"],
            "fix": "a `stack` name of its own in this doze.hcl; or doze up, at a terminal, which asks",
        }});
        let ran = crate::act::read_ran(false, &env.to_string(), "");
        let f = failure_of("Couldn't start shop", Path::new("/nowhere"), &ran.printed)
            .beside(ran.advice);
        assert_eq!(
            f.problem,
            "shop-db is not taken: it is used by a project with the same stack name"
        );
        assert_eq!(f.advice.notes.len(), 2);
        assert!(f.advice.fix.ends_with("doze up, at a terminal, which asks"));
        // What Copy takes has it too.
        assert_eq!(f.lines.len(), 4, "{:?}", f.lines);
    }

    #[test]
    fn only_the_last_forty_lines_are_kept() {
        let out: String = (0..50).map(|i| format!("line {i}\n")).collect();
        let f = failure_of("x", Path::new("/"), &out);
        assert_eq!(f.lines.len(), 40);
        assert_eq!(f.lines.first().map(String::as_str), Some("line 10"));
    }
}
