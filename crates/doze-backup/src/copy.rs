//! A block's data out of its places into a backup. Nobody may be writing to it.

use crate::folder;
use crate::manifest::Block;
use crate::mounted::Mounted;
use crate::written::Written;
use crate::{Engine, Place, Spot, Stop, Until};
use std::io::{self, Write};

/// The name of a block or a volume as part of an entry's: nothing in one may lead elsewhere.
fn entry(block: &str, part: &str) -> String {
    let plain = |name: &str| -> String {
        let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        name.chars().map(|c| if ok(c) { c } else { '-' }).collect()
    };
    format!("{}/{}.tar.gz", plain(block), plain(part))
}

/// The parts of `block` that have a spot in `spots`, into `to`. A part without one is said to have had nothing.
///
/// # Errors
/// The engine, a folder or the disk says no, or `stop` does.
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
    let mounted = match volumes.first() {
        Some((container, ..)) => {
            let all: Vec<_> = volumes
                .iter()
                .map(|(_, part, name)| (*part, *name))
                .collect();
            Some(Mounted::of(engine, container, &all)?)
        }
        None => None,
    };
    for part in &mut block.parts {
        let Some(spot) = its(&part.name) else {
            continue;
        };
        let named = entry(&block.name, &part.name);
        match (&spot.place, &mounted) {
            (Place::Folder(at), _) => {
                to.part(&named, part, |w| {
                    folder::pack(at, &mut Told { to: w, stop })
                })?;
            }
            (Place::Volume { .. }, Some(m)) => {
                let from = m.read(&part.name)?;
                to.part(&named, part, |w| {
                    io::copy(&mut Until { from, stop }, w).map(drop)
                })?;
            }
            (Place::Volume { .. }, None) => {}
        }
    }
    mounted.map_or(Ok(()), Mounted::close)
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
