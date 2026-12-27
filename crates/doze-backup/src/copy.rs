//! A block's data out of its places into a backup. Nobody may be writing to it.

use crate::manifest::Block;
use crate::written::Written;
use crate::{Engine, Place, Spot, Stop};
use doze_volume_copy::mounted::{Mounted, asleep};
use doze_volume_copy::{Until, folder};
use std::io::{self, Write};

/// The name of the entry `n`: the number tells it from every other, and the rest is for a person who lists the file. The
/// manifest says which part it is. Nothing in one leads elsewhere, and a tar has room for any.
fn entry(n: usize, block: &str, part: &str) -> String {
    let plain = |name: &str| -> String {
        let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        let all = name.chars().map(|c| if ok(c) { c } else { '-' });
        all.take(30).collect()
    };
    format!("{n}-{}-{}.tar.gz", plain(block), plain(part))
}

/// The parts of `block` that have a spot in `spots`, into `to`. A part without one is said to have had nothing.
///
/// # Errors
/// The engine, a folder or the disk says no, or `stop` does; its container ran meanwhile.
pub fn block(
    engine: &Engine,
    to: &mut Written,
    block: &mut Block,
    spots: &[Spot],
    stop: Stop<'_>,
) -> io::Result<()> {
    let its = |part: &str| {
        let mut all = spots.iter();
        all.find(|s| s.block == block.name && s.part == part)
    };
    let volumes: Vec<(&str, &str, &str)> = spots
        .iter()
        .filter(|s| s.block == block.name)
        .filter_map(|s| match &s.place {
            Place::Volume {
                name, container, ..
            } => Some((container.as_str(), s.part.as_str(), name.as_str())),
            Place::Folder(_) => None,
        })
        .collect();
    let mut ran = None;
    let mounted = match volumes.first() {
        Some((container, ..)) => {
            ran = Some((*container, asleep(engine, container)?));
            let all: Vec<_> = volumes
                .iter()
                .map(|(_, part, name)| (*part, *name))
                .collect();
            Some(Mounted::of(engine, container, &all, stop)?)
        }
        None => None,
    };
    for part in &mut block.parts {
        let Some(spot) = its(&part.name) else {
            continue;
        };
        let named = entry(to.parts() + 1, &block.name, &part.name);
        match (&spot.place, &mounted) {
            (Place::Folder(at), _) => {
                to.part(&named, part, |w| {
                    folder::pack(at, &mut Told { to: w, stop })
                })?;
            }
            (Place::Volume { .. }, Some(m)) => {
                let from = m.read(&part.name, stop)?;
                to.part(&named, part, |w| {
                    io::copy(&mut Until { from, stop }, w).map(drop)
                })?;
            }
            (Place::Volume { .. }, None) => {}
        }
    }
    mounted.map_or(Ok(()), Mounted::close)?;
    match ran {
        Some((container, before)) if asleep(engine, container)? != before => Err(io::Error::other(
            format!("somebody started the container {container} while it was copied"),
        )),
        _ => Ok(()),
    }
}

/// Whether there is anything in the folder at `at`, and how many bytes its files have.
///
/// # Errors
/// It cannot be read.
pub fn measure(at: &std::path::Path) -> io::Result<(bool, u64)> {
    folder::measure(at)
}

/// Writes until it is told to stop.
struct Told<'a> {
    to: &'a mut dyn Write,
    stop: Stop<'a>,
}

impl Write for Told<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if (self.stop)() {
            return Err(io::Error::other(crate::STOPPED));
        }
        self.to.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.flush()
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn every_part_has_an_entry_of_its_own_that_a_tar_has_room_for() {
        let long = "v".repeat(200);
        let of = [
            (1, "a b", "c"),
            (2, "a-b", "c"),
            (3, "../x", "/etc"),
            (4, "db", &long),
        ];
        let all: Vec<String> = of.iter().map(|(n, b, p)| entry(*n, b, p)).collect();
        assert_eq!(all[0], "1-a-b-c.tar.gz");
        assert_eq!(all[1], "2-a-b-c.tar.gz");
        assert_eq!(all[2], "3----x--etc.tar.gz");
        assert!(all[3].len() < 90);
    }
}
