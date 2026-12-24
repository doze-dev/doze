//! What a stack that asks for its part of a shared container is told: whose part a record is, and which number is free.
//!
//! The stack says who it is: its name and its folder, over a socket only this user can open. A program of the same user
//! can say anything there; what is ruled out is a mistake, two projects that both mean "their" part.
//!
//! | A part of that name | its folder                                | then |
//! |---------------------|-------------------------------------------|------|
//! | none                | –                                         | a new one, with a password of its own and the lowest free number |
//! | one                 | the one that asks (or the same, by a link)| theirs |
//! | one                 | gone                                      | theirs: the project was moved, and its data goes with it |
//! | one                 | another that is there                     | refused |
//! | one                 | cannot be looked at, or on a disk that is not plugged in | refused: it may be there |

use super::state::{Input, Phase, step};
use super::store::{Record, Users, name};
use super::words;
use std::path::Path;

/// Who asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Asker<'a> {
    pub stack: &'a str,
    pub dir: &'a str,
}

/// What there is to give in a container.
#[derive(Debug, Clone, Copy)]
pub(super) struct Room<'a> {
    /// Its key; it is on the record already (`key.rs`).
    pub container: &'a str,
    /// How many numbers there are; `None`: no part uses its number.
    pub numbers: Option<u32>,
}

/// `who`'s record, made when it has none; `password` is what a new one gets.
///
/// # Errors
/// The name is another folder's, or no stack's; no number is left.
pub(super) fn join<'u>(
    users: &'u mut Users,
    room: Room<'_>,
    who: Asker<'_>,
    password: impl FnOnce() -> Result<String, String>,
) -> Result<&'u mut Record, String> {
    name(who.stack)?;
    if !Path::new(who.dir).is_absolute() {
        return Err(format!(
            "{:?} is not the whole path of a project's folder",
            who.dir
        ));
    }
    let shared = users
        .get_mut(room.container)
        .ok_or_else(|| format!("there is no shared container {}", room.container))?;
    let (image, records) = (shared.image.as_str(), &mut shared.parts);
    let at = match records.iter().position(|r| r.stack == who.stack) {
        Some(at) => at,
        None => {
            let number = free(records, image, room.numbers)?;
            records.push(Record {
                stack: who.stack.to_owned(),
                dir: who.dir.to_owned(),
                number,
                password: password()?,
                phase: Phase::Wanted,
                why: String::new(),
            });
            records.len() - 1
        }
    };
    let record = records
        .get_mut(at)
        .ok_or_else(|| "the record was lost".to_owned())?;
    match held_by(&record.dir, who.dir) {
        Held::Same => {}
        Held::Gone => who.dir.clone_into(&mut record.dir),
        held => return Err(elsewhere(image, record, held)),
    }
    if let Some((Some(phase), _)) = step(Some(&record.phase), Input::Join) {
        record.phase = phase;
    }
    Ok(record)
}

/// `who`'s record in `container`, for something that is only done to one's own part.
///
/// # Errors
/// It has none, or the one of its name is another folder's.
pub(super) fn own<'u>(
    users: &'u Users,
    container: &str,
    who: Asker<'_>,
) -> Result<&'u Record, String> {
    let (image, all) = users
        .get(container)
        .map_or((container, &[][..]), |s| (s.image.as_str(), &s.parts));
    let record = all
        .iter()
        .find(|r| r.stack == who.stack)
        .ok_or_else(|| words::nothing(image, who.stack))?;
    match held_by(&record.dir, who.dir) {
        Held::Same | Held::Gone => Ok(record),
        held => Err(elsewhere(image, record, held)),
    }
}

fn elsewhere(image: &str, record: &Record, held: Held) -> String {
    let (stack, dir) = (&record.stack, &record.dir);
    let maybe = match held {
        Held::Unknown => ", which cannot be looked at now (its disk may not be plugged in)",
        _ => "",
    };
    format!(
        "the shared {image} already keeps data for a stack called {stack:?}, in {dir}{maybe}. Set another stack = \"…\" in this project's doze.hcl"
    )
}

/// The lowest number nobody has.
fn free(records: &[Record], image: &str, numbers: Option<u32>) -> Result<u32, String> {
    let most = numbers.unwrap_or(u32::MAX);
    if let Some(n) = (1..=most).find(|n| records.iter().all(|r| r.number != *n)) {
        return Ok(n);
    }
    let have: Vec<&str> = records.iter().map(|r| r.stack.as_str()).collect();
    Err(format!(
        "the shared {image} has room for {most} projects, and {} have it. Deleting the data of one of them there makes room; or give this project a container of its own",
        have.join(", ")
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Same,
    Gone,
    There,
    Unknown,
}

/// The folder a record names, against the one that asks.
fn held_by(recorded: &str, asking: &str) -> Held {
    if recorded == asking {
        return Held::Same;
    }
    let (recorded, asking) = (Path::new(recorded), Path::new(asking));
    if let (Ok(a), Ok(b)) = (recorded.canonicalize(), asking.canonicalize())
        && a == b
    {
        return Held::Same;
    }
    match recorded.try_exists() {
        Ok(true) => Held::There,
        Ok(false) if !away(recorded, &|p| p.exists()) => Held::Gone,
        Ok(false) | Err(_) => Held::Unknown,
    }
}

/// Whether `dir`, which is not there, is on a disk that is not there either: the nearest folder above it that exists is
/// one that disks are mounted in, or there is none (a drive).
fn away(dir: &Path, exists: &dyn Fn(&Path) -> bool) -> bool {
    let Some(near) = dir.ancestors().find(|p| exists(p)) else {
        return true;
    };
    let is = |p: &str| near == Path::new(p);
    let under = |p: &str| near.parent() == Some(Path::new(p));
    is("/Volumes")
        || is("/mnt")
        || is("/media")
        || under("/media")
        || is("/run/media")
        || under("/run/media")
}

#[cfg(test)]
#[path = "ask_tests.rs"]
mod tests;
