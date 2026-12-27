//! Where each container block of a stack keeps its data: in a container of the stack's own, or in one that projects share. When doze.hcl says another place than the last time the stack ran, the data does not move: the block
//! starts with what is in the new place, which is nothing the first time, and what is in the old one stays there.
//!
//! That is a person's to decide, so it is written down which places a stack ran with, and a daemon does not start with
//! others until `doze up` was answered yes ([`accept`]). What runs now is stopped only after that.

use crate::ctl::{self, RunDir};
use doze_config::{Config, Kind};
use doze_order::Keyed;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

/// Where a block keeps its data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A container of the stack's own.
    Own,
    /// The shared container of this name.
    Shared(String),
}

impl Place {
    fn word(&self) -> &str {
        match self {
            Place::Own => "own",
            Place::Shared(name) => name,
        }
    }

    fn read(word: &str) -> Place {
        match word {
            "own" => Place::Own,
            name => Place::Shared(name.to_owned()),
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
    /// What it means.
    #[must_use]
    pub fn said(&self) -> String {
        let to = match &self.to {
            Place::Own => "a container of this project's own".to_owned(),
            Place::Shared(name) => format!("the shared container {name}"),
        };
        let kept = match &self.from {
            Place::Own => "in the container of its own".to_owned(),
            Place::Shared(name) => format!("in the shared container {name}"),
        };
        format!(
            "{} moves to {to}, and finds there what that has: nothing the first time. What it holds now is kept, {kept}",
            self.block
        )
    }
}

/// The blocks of `cfg` whose data is not where it was when the stack last ran. A shared container that is not there holds
/// nothing: the stack was refused it, or a person deleted it since.
///
/// # Errors
/// What is written down does not read, so it is not known.
pub fn moves(run: &RunDir, cfg: &Config) -> Result<Vec<Move>, String> {
    let mut all = between(&then(run)?, now(cfg));
    all.retain(|m| match &m.from {
        Place::Own => true,
        Place::Shared(name) => crate::share::on_record(Path::new(&cfg.home), name),
    });
    Ok(all)
}

/// Why a daemon does not start with `moves`; `None` when there are none.
#[must_use]
pub fn refusal(moves: &[Move]) -> Option<String> {
    let said: Vec<String> = moves.iter().map(Move::said).collect();
    (!said.is_empty()).then(|| said.join(". "))
}

/// The places of `cfg` are the stack's from now on. A block that is not in it keeps the place it had: its data is there.
///
/// # Errors
/// They could not be written down, or what is there does not read.
pub fn accept(run: &RunDir, cfg: &Config) -> io::Result<()> {
    let mut all = then(run).map_err(io::Error::other)?;
    all.extend(now(cfg));
    let words: BTreeMap<&str, &str> = all.iter().map(|(b, p)| (b.as_str(), p.word())).keyed();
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
            let place = match i.shared() {
                Some(shared) => Place::Shared(shared.name.clone()),
                None if i.kind() == Kind::Container => Place::Own,
                None => return None,
            };
            Some((i.name.clone(), place))
        })
        .keyed()
}

/// As written down; a container block of a stack that last ran with a doze from before that was its own.
///
/// # Errors
/// It is there and does not read. That is not a stack that never ran: its data may be left behind, and that is to be asked.
fn then(run: &RunDir) -> Result<Places, String> {
    let blocks = ctl::blocks(run).unwrap_or_default();
    let own = blocks
        .into_iter()
        .filter(|(_, b)| b.kind == Kind::Container);
    let mut all: Places = own.map(|(name, _)| (name, Place::Own)).keyed();
    let words = written(&file(run))?;
    all.extend(words.into_iter().map(|(b, w)| (b, Place::read(&w))));
    Ok(all)
}

fn written(file: &Path) -> Result<BTreeMap<String, String>, String> {
    let read = match std::fs::read(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        read => read.map_err(|e| e.to_string()),
    };
    read.and_then(|text| serde_json::from_slice(&text).map_err(|e| e.to_string()))
        .map_err(|e| {
            format!(
                "{} does not read ({e}). It says where each block of the stack keeps its data, so doze does not know whether a start would leave data behind. If no container changed its name, the stack's name or `shared` since the stack last ran, delete that file and start again",
                file.display()
            )
        })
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
