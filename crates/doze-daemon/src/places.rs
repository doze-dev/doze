//! Where each container block of a stack keeps its data: in a container of the stack's own, or in one that projects share. When doze.hcl says another place than the last time the stack ran, the data does not move: the block
//! starts with what is in the new place, which is nothing the first time, and what is in the old one stays there.
//!
//! That is a person's to decide, so it is written down which places a stack ran with, and a daemon does not start with
//! others until `doze up` was answered yes ([`accept`]). What runs now is stopped only after that.

use crate::container::last::wrote;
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

/// What is known of a block that has run.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Known {
    place: Place,
    /// Every name the stack had while the block ran in a container of its own: under each there is one, with its data.
    stacks: Vec<String>,
    /// The image that it was last let start with; empty: not known.
    image: String,
}

type Places = BTreeMap<String, Known>;

/// What a start would leave data behind for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Change {
    /// `shared` was turned on or off, or names another container.
    Place { from: Place, to: Place },
    /// The stack has another name, and with it every container of its own.
    Stack {
        was: String,
        is: String,
        blocks: Vec<String>,
    },
    /// Its data was written by another major version of the database.
    Version { was: String, is: String },
    /// The block is new, and one that is gone was of the same image.
    Block {
        was: String,
        stack: String,
        image: String,
    },
}

/// A block, or all those of a stack with a new name, whose data is somewhere else now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Move {
    pub block: String,
    change: Change,
}

impl Move {
    /// What it means.
    #[must_use]
    pub fn said(&self) -> String {
        let block = &self.block;
        match &self.change {
            Change::Place { from, to } => {
                let to = match to {
                    Place::Own => "a container of this project's own".to_owned(),
                    Place::Shared(name) => format!("the shared container {name}"),
                };
                let kept = match from {
                    Place::Own => "in the container of its own".to_owned(),
                    Place::Shared(name) => format!("in the shared container {name}"),
                };
                format!(
                    "{block} moves to {to}, and finds there what that has: nothing the first time. What it holds now is kept, {kept}"
                )
            }
            Change::Stack { was, is, blocks } => {
                let old: Vec<String> = blocks.iter().map(|b| container_of(was, b)).collect();
                let (starts, held) = match blocks.as_slice() {
                    [_] => ("starts", "What it holds now is kept, in the container"),
                    _ => ("start", "What they hold now is kept, in the containers"),
                };
                format!(
                    "the stack was called {was} when it last ran and is called {is} now, so {block} {starts} with what {is} has: nothing the first time. {held} {}. To go on with it, put `stack = \"{was}\"` in doze.hcl",
                    old.join(", ")
                )
            }
            Change::Version { was, is } => format!(
                "the data of {block} was last used by {was}, and doze.hcl has {is}: a database often does not start on the data of another major version, or changes it so that the old one cannot read it any more. To have a way back, put {was} back, run `doze backup {block}`, and then change it"
            ),
            Change::Block { was, stack, image } => format!(
                "{block} is new and starts empty, and {was}, of the same image ({image}), is not in doze.hcl any more. If {block} is {was} with another name: its data is kept, in the container {}, and to go on with it, call the block {was} again",
                container_of(stack, was)
            ),
        }
    }
}

impl Move {
    /// Data stays behind; else it is used, by another version.
    #[must_use]
    pub fn leaves(&self) -> bool {
        !matches!(self.change, Change::Version { .. })
    }
}

fn container_of(stack: &str, block: &str) -> String {
    format!("{stack}-{block}")
}

/// The blocks of `cfg` whose data is not where it was when the stack last ran. A shared container that is not there holds
/// nothing: the stack was refused it, or a person deleted it since.
///
/// # Errors
/// What is written down does not read, so it is not known.
pub fn moves(run: &RunDir, cfg: &Config) -> Result<Vec<Move>, String> {
    let (then, now) = (then(run)?, now(cfg));
    let mut all = moved(&then, &now);
    all.retain(|m| match &m.change {
        Change::Place {
            from: Place::Shared(name),
            ..
        } => crate::share::on_record(Path::new(&cfg.home), name),
        _ => true,
    });
    let clusters = Path::new(&cfg.data_dir).join("clusters");
    let holds = |block: &str| crate::container::last::held_data(&clusters.join(block));
    all.extend(stack_renamed(&then, &now, &cfg.stack(), holds));
    all.extend(blocks_renamed(&then, &now, cfg, holds));
    all.extend(versions(&then, &now, cfg));
    Ok(all)
}

/// The name that the stack had when its containers last kept data, if `cfg` has another: under `cfg`'s they would start
/// empty. `run`: of the state folder that `cfg` names, which a project may have had before its folder was moved. Where not
/// all of them ran under one name last, it is `ran_as`, if one did.
///
/// # Errors
/// What is written down does not read, so it is not known.
pub fn kept_under(run: &RunDir, cfg: &Config, ran_as: &str) -> Result<Option<String>, String> {
    let (then, now) = (then(run)?, now(cfg));
    let clusters = Path::new(&cfg.data_dir).join("clusters");
    let own = now.iter().filter(|(_, n)| n.place == Place::Own);
    let last = own.filter_map(|(block, _)| {
        let known = then.get(block).filter(|k| k.place == Place::Own)?;
        let last = known.stacks.last()?;
        crate::container::last::held_data(&clusters.join(block)).then_some(last)
    });
    let all: Vec<&String> = last.collect();
    let is = cfg.stack();
    let ran = all.iter().find(|name| **name == ran_as).or(all.first());
    Ok(ran.filter(|name| ***name != is).map(|name| (*name).clone()))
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
    for (block, new) in now(cfg) {
        let known = all.entry(block).or_insert_with(|| Known {
            stacks: Vec::new(),
            ..new.clone()
        });
        known.place = new.place;
        known.image = new.image;
        for stack in new.stacks {
            // The last is the one it ran under last: a stack may take an old name again.
            known.stacks.retain(|s| *s != stack);
            known.stacks.push(stack);
        }
    }
    let mut words: BTreeMap<String, String> = BTreeMap::new();
    for (block, known) in &all {
        for (of, said) in [
            (STACKS, known.stacks.join(",")),
            (IMAGE, known.image.clone()),
        ] {
            if !said.is_empty() {
                words.insert(format!("{block}{of}"), said);
            }
        }
        words.insert(block.clone(), known.place.word().to_owned());
    }
    let text = serde_json::to_vec_pretty(&words)?;
    doze_os::fs::private_dir(run.path())?;
    doze_fs::fs::write_durably_private(&doze_fs::fs::RealFs, &file(run), &text)
}

/// Beside a block's place, under its name with one of these, which no block's name can end in: an older doze reads the
/// file too, and takes them for blocks that doze.hcl does not have.
const STACKS: &str = ":stacks";
const IMAGE: &str = ":image";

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
            let known = Known {
                stacks: match place {
                    Place::Own => vec![cfg.stack()],
                    Place::Shared(_) => Vec::new(),
                },
                image: i.container().map_or_else(String::new, |c| c.image.clone()),
                place,
            };
            Some((i.name.clone(), known))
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
        .filter(|(_, b)| b.kind == Kind::Container)
        .map(|(name, _)| (name, "own".to_owned()));
    let mut words: BTreeMap<String, String> = own.keyed();
    words.extend(written(&file(run))?);
    // Of a stack that last ran with a doze that wrote no names here.
    let last = run.path().parent().and_then(|state| {
        let record = doze_projects::load(state).ok().flatten()?;
        (!record.name.is_empty()).then_some(record.name)
    });
    let of = |block: &str, what: &str| words.get(&format!("{block}{what}")).cloned();
    let blocks = words.iter().filter(|(k, _)| !k.contains(':'));
    Ok(blocks
        .map(|(block, word)| {
            let place = Place::read(word);
            let stacks = match (of(block, STACKS), &place) {
                (Some(all), _) => all.split(',').map(str::to_owned).collect(),
                (None, Place::Own) => last.clone().into_iter().collect(),
                (None, Place::Shared(_)) => Vec::new(),
            };
            let image = of(block, IMAGE).unwrap_or_default();
            let known = Known {
                place,
                stacks,
                image,
            };
            (block.clone(), known)
        })
        .keyed())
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

fn moved(then: &Places, now: &Places) -> Vec<Move> {
    let each = now.iter().filter_map(|(block, new)| {
        let (from, to) = (then.get(block)?.place.clone(), new.place.clone());
        (from != to).then(|| Move {
            block: block.clone(),
            change: Change::Place { from, to },
        })
    });
    each.collect()
}

/// The blocks that ran under other stack names only: one of them, since each start asks. The last is where the newest data
/// is.
fn stack_renamed(then: &Places, now: &Places, is: &str, holds: impl Fn(&str) -> bool) -> Vec<Move> {
    let mut all: Vec<(String, Vec<String>)> = Vec::new();
    for (block, new) in now.iter().filter(|(_, n)| n.place == Place::Own) {
        let Some(known) = then.get(block).filter(|k| k.place == new.place) else {
            continue;
        };
        let Some(was) = known.stacks.last() else {
            continue;
        };
        if known.stacks.iter().any(|s| s == is) || !holds(block) {
            continue;
        }
        match all.iter_mut().find(|(w, _)| w == was) {
            Some((_, blocks)) => blocks.push(block.clone()),
            None => all.push((was.clone(), vec![block.clone()])),
        }
    }
    let one = |(was, blocks): (String, Vec<String>)| Move {
        block: blocks.join(", "),
        change: Change::Stack {
            was,
            is: is.to_owned(),
            blocks,
        },
    };
    all.into_iter().map(one).collect()
}

/// The new blocks of the image of one that is not in doze.hcl any more, not even turned off.
fn blocks_renamed(
    then: &Places,
    now: &Places,
    cfg: &Config,
    holds: impl Fn(&str) -> bool,
) -> Vec<Move> {
    let gone = |block: &str| !cfg.instances.iter().any(|i| i.name == block);
    let mut found = Vec::new();
    for (block, new) in now.iter().filter(|(b, _)| !then.contains_key(*b)) {
        let of_it = |(b, k): &(&String, &Known)| {
            k.place == Place::Own
                && !k.image.is_empty()
                && unversioned(&k.image) == unversioned(&new.image)
                && gone(b)
                && holds(b)
        };
        let Some((was, known)) = then.iter().find(of_it) else {
            continue;
        };
        found.push(Move {
            block: block.clone(),
            change: Change::Block {
                was: was.clone(),
                stack: known.stacks.last().cloned().unwrap_or_else(|| cfg.stack()),
                image: unversioned(&known.image),
            },
        });
    }
    found
}

/// The blocks that stay where they are, with another major version of their database than was last ready on their data. A
/// yes is remembered by the image it was to.
fn versions(then: &Places, now: &Places, cfg: &Config) -> Vec<Move> {
    let of = |(block, new): (&String, &Known)| {
        let known = then.get(block)?;
        let stays = known.place == new.place
            && (new.place != Place::Own || known.stacks.contains(&cfg.stack()));
        if !stays || known.image == new.image {
            return None;
        }
        let was = match &new.place {
            Place::Own => {
                let i = cfg.instance(block)?;
                let want = crate::container::Want::to_look(cfg, i, i.container()?);
                wrote(Path::new(&cfg.cluster_dir(block)), Some(&want))
            }
            // Which version this stack had is not known: another project may have given it the one it has now, and that is
            // asked about as every difference between two projects is.
            Place::Shared(_) if known.image.is_empty() => None,
            Place::Shared(name) => {
                let key = doze_projects::shared::key(Path::new(&cfg.home));
                wrote(&key.dir().join("clusters").join(name), None)
            }
        }?;
        crate::container::series::crosses(&was, &new.image).then(|| Move {
            block: block.clone(),
            change: Change::Version {
                was,
                is: new.image.clone(),
            },
        })
    };
    now.iter().filter_map(of).collect()
}

/// `image` without its tag and its digest.
fn unversioned(image: &str) -> String {
    let name = image.split('@').next().unwrap_or(image);
    let slash = name.rfind('/').map_or(0, |i| i + 1);
    let tag = name.get(slash..).and_then(|last| last.find(':'));
    tag.and_then(|t| name.get(..slash + t))
        .unwrap_or(name)
        .to_owned()
}

#[cfg(test)]
#[path = "places_tests.rs"]
mod tests;
