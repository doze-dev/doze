//! Where each container block of a stack keeps its data: in a container of the stack's own, or in its part of one that
//! projects share. When doze.hcl says another place than the last time the stack ran, the data does not move: the block
//! starts with what is in the new place, which is nothing the first time, and what is in the old one stays there.
//!
//! That is a person's to decide, so it is written down which places a stack ran with, and a daemon does not start with
//! others until `doze up` was answered yes ([`accept`]). What runs now is stopped only after that.

use crate::ctl::{self, RunDir};
use doze_config::{Config, Kind, SharedImage};
use std::collections::BTreeMap;
use std::io;

/// Where a block keeps its data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A container of the stack's own.
    Own,
    /// The stack's part of the shared container of this image.
    Shared(String),
}

impl Place {
    fn word(&self) -> &str {
        match self {
            Place::Own => "own",
            Place::Shared(image) => image,
        }
    }

    fn read(word: &str) -> Place {
        match word {
            "own" => Place::Own,
            image => Place::Shared(image.to_owned()),
        }
    }
}

type Places = BTreeMap<String, Place>;

/// A block whose data is somewhere else now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub block: String,
    pub from: Place,
    pub to: Place,
}

impl Move {
    /// What it means, for `stack`.
    #[must_use]
    pub fn said(&self, stack: &str) -> String {
        let to = match &self.to {
            Place::Own => "a container of this project's own".to_owned(),
            Place::Shared(image) => format!("the shared {image}"),
        };
        let kept = match &self.from {
            Place::Own => "in the container of its own".to_owned(),
            Place::Shared(image) => format!("in {stack}'s part of the shared {image}"),
        };
        format!(
            "{} moves to {to}: it starts empty there, or with what it left there before. What it holds now is kept, {kept}",
            self.block
        )
    }
}

/// The blocks of `cfg` whose data is not where it was when the stack last ran.
#[must_use]
pub fn moves(run: &RunDir, cfg: &Config) -> Vec<Move> {
    between(&then(run), now(cfg))
}

/// Why a daemon does not start with `moves`; `None` when there are none.
#[must_use]
pub fn refusal(moves: &[Move], stack: &str) -> Option<String> {
    let said: Vec<String> = moves.iter().map(|m| m.said(stack)).collect();
    (!said.is_empty()).then(|| said.join(". "))
}

/// The places of `cfg` are the stack's from now on. A block that is not in it keeps the place it had: its data is there.
///
/// # Errors
/// They could not be written down.
pub fn accept(run: &RunDir, cfg: &Config) -> io::Result<()> {
    let mut all = then(run);
    all.extend(now(cfg));
    let words: BTreeMap<&str, &str> = all.iter().map(|(b, p)| (b.as_str(), p.word())).collect();
    let text = serde_json::to_vec_pretty(&words)?;
    doze_os::fs::private_dir(run.path())?;
    doze_fs::fs::write_durably_private(&doze_fs::fs::RealFs, &file(run), &text)
}

fn file(run: &RunDir) -> std::path::PathBuf {
    run.path().join("places.json")
}

fn now(cfg: &Config) -> Places {
    let blocks = cfg.instances.iter().filter(|i| i.enabled);
    blocks
        .filter_map(|i| {
            let place = match i.uses() {
                // As every spelling of it is written here; one that is no image is refused by the load.
                Some(image) => Place::Shared(
                    SharedImage::read(image).map_or_else(|_| image.to_owned(), |i| i.to_string()),
                ),
                None if i.kind() == Kind::Container => Place::Own,
                None => return None,
            };
            Some((i.name.clone(), place))
        })
        .collect()
}

/// As written down; a container block of a stack that last ran with a doze from before that was its own.
fn then(run: &RunDir) -> Places {
    let blocks = ctl::blocks(run).unwrap_or_default();
    let own = blocks
        .into_iter()
        .filter(|(_, b)| b.kind == Kind::Container);
    let mut all: Places = own.map(|(name, _)| (name, Place::Own)).collect();
    let text = std::fs::read(file(run)).unwrap_or_default();
    let words: BTreeMap<String, String> = serde_json::from_slice(&text).unwrap_or_default();
    all.extend(words.into_iter().map(|(b, w)| (b, Place::read(&w))));
    all
}

fn between(then: &Places, now: Places) -> Vec<Move> {
    now.into_iter()
        .filter_map(|(block, to)| {
            let from = then.get(&block)?.clone();
            (from != to).then_some(Move { block, from, to })
        })
        .collect()
}

#[cfg(test)]
#[path = "places_tests.rs"]
mod tests;
