//! What differs by a value that was given here or where the stack was started (`--var`, the shell's environment), and not by
//! an edit. Nobody edited a block then, though it comes out otherwise: `doze sync` blames the variable for it, and `doze
//! status` says nothing, for following "doze up" would take the value away.

use super::Drift;
use crate::stack::Stack;
use doze_config::inputs::{Edited, Inputs};
use doze_config::plain::Edits;

/// What is known of the values that were given.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) enum Given {
    /// No variable has another value than the daemon got.
    #[default]
    Same,
    /// One has, and what was edited beside that is this.
    Beside(Edits),
    /// One has, and which blocks were edited cannot be told: an older doze noted none of it, or the files make nothing without
    /// a value.
    Unknown,
}

impl Given {
    pub(super) fn of(
        stack: &Stack,
        cfg: &doze_config::Config,
        then: &Inputs,
        edited: &Edited,
    ) -> Given {
        if edited.values.is_empty() {
            return Given::Same;
        }
        let now = stack.loader.plain(&stack.project, cfg);
        let edits = now.and_then(|now| Edits::between(then, &now));
        edits.map_or(Given::Unknown, Given::Beside)
    }

    /// Whether the block `name`, which comes out otherwise, does only by a value that was given.
    pub(super) fn alone(&self, name: &str) -> bool {
        matches!(self, Given::Beside(edits) if !edits.block(name))
    }

    /// So of the stack-wide setting `name`.
    pub(super) fn alone_sets(&self, name: &str) -> bool {
        matches!(self, Given::Beside(edits) if !edits.setting(name))
    }

    /// The variables that a saved `.env` or `*.auto.doze.vars` gives another value, where doze.hcl was edited too.
    pub(super) fn saved(&self, edited: &Edited) -> Vec<String> {
        let mut all = edited.auto.clone();
        if let Given::Beside(edits) = self {
            let dotenv = edited.values.iter().filter(|name| edits.dotenv(name));
            all.extend(dotenv.cloned());
        }
        all.retain(|_| edited.files);
        all
    }

    /// The variables to name for it: where doze.hcl was edited too (not `same_text`), those that no edit gave another value.
    pub(super) fn variables(&self, edited: Edited) -> Vec<String> {
        match self {
            Given::Beside(edits) if edited.files => {
                let mut all = edited.values;
                all.retain(|name| !edits.variable(name));
                all
            }
            _ => edited.variables,
        }
    }
}

impl Drift {
    /// What was edited, where that is doze.hcl and a file of variables: which of the two a block differs by is not known.
    pub(super) fn both(&self) -> Option<String> {
        match self.saved.as_slice() {
            [] => None,
            [one] => Some(format!("doze.hcl and the variable {one}")),
            all => Some(format!("doze.hcl and the variables {}", all.join(", "))),
        }
    }

    /// The blocks and settings that differ by an edit of those.
    pub(super) fn both_reason(&self) -> Option<String> {
        let both = self.both()?;
        let settings = self.settings.iter().filter(|s| !self.given.alone_sets(s));
        let blocks = self.changes.iter().filter(|(.., what)| *what == "changed");
        let blocks = blocks.map(|(name, ..)| name);
        let blocks = blocks.filter(|name| !self.given.alone(name));
        let what: Vec<&str> = settings.chain(blocks).map(String::as_str).collect();
        (!what.is_empty()).then(|| format!("{both} changed ({})", what.join(", ")))
    }

    /// [`Self::not_applied`], for `doze status`: without what differs because a variable has another value here than where the
    /// stack was started. What a saved `*.auto.doze.vars` or `.env` gives is an edit.
    pub(crate) fn edits_not_applied(mut self) -> Option<String> {
        match std::mem::take(&mut self.given) {
            Given::Same => {}
            Given::Beside(edits) => {
                self.changes
                    .retain(|(name, _, what)| *what != "changed" || edits.block(name));
                self.urls.retain(|(name, _)| edits.url(name));
                self.settings.retain(|name| edits.setting(name));
                // One of doze.hcl itself is said by the blocks.
                self.variables
                    .retain(|name| self.same_text && edits.variable(name));
                self.unnamed &= !self.same_text || self.dotenv || !self.variables.is_empty();
            }
            Given::Unknown if self.dotenv => self.variables.clear(),
            Given::Unknown => {
                let had = self.changes.len() + self.settings.len();
                self.changes.retain(|(.., what)| *what != "changed");
                self.settings.clear();
                self.urls.clear();
                self.variables.clear();
                // With the same text only a value can be why.
                self.unnamed = !self.same_text
                    && (self.unnamed || had > self.changes.len() + self.settings.len());
            }
        }
        self.not_applied()
    }
}
