//! What is in a block's places replaced by what is in a backup. It is safe to do again from the start, whatever a run
//! before it left, and until it is done nothing may start on those places (`note.rs`).
//!
//! | A part            | How                                                                              |
//! |-------------------|----------------------------------------------------------------------------------|
//! | a folder          | unpacked beside it (`<name>.restoring`), the old one moved aside, the new one named |
//! | a volume          | removed and made anew with the labels it is given, then filled (the engine renames none) |
//! | one with nothing  | removed; doze makes it at the next start                                         |

use crate::manifest::Part;
use crate::opened::Opened;
use crate::{Engine, Place, Spot, Stop, settled};
use doze_volume_copy::Until;
use doze_volume_copy::folder::{self, LeftOut};
use doze_volume_copy::mounted::{Mounted, emptied};
use doze_volume_copy::walk::Whole;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Each of `spots` as `from` has it; the links in folders that were left out, each with why.
///
/// # Errors
/// The engine, the disk or the file says no, or `stop` does. Some of the spots may then hold the new data.
pub fn replace(
    engine: &Engine,
    from: &Opened,
    spots: &[Spot],
    stop: Stop<'_>,
) -> io::Result<Vec<String>> {
    let mut left_out = Vec::new();
    let mut filled: Vec<(&str, &str, &str, &Part)> = Vec::new();
    for s in spots {
        let part = from.manifest.block(&s.block).and_then(|b| b.part(&s.part));
        let part = part.filter(|p| p.file.is_some());
        match &s.place {
            Place::Folder(at) => {
                let out = into_folder(from, part, at, stop)?;
                let said = |(at, why): &(PathBuf, &str)| {
                    format!("the link {} of {}: {why}", doze_os::fs::shown(at), s.block)
                };
                left_out.extend(out.iter().map(said));
            }
            Place::Volume {
                name,
                container,
                labels,
            } => {
                emptied(engine, (container, name), part.map(|_| labels))?;
                filled
                    .extend(part.map(|p| (container.as_str(), s.part.as_str(), name.as_str(), p)));
            }
        }
    }
    let mut left = filled.as_slice();
    // Those of one container are mounted at once: the engine starts one helper for them all.
    while let Some((container, ..)) = left.first() {
        let n = left.iter().take_while(|v| v.0 == *container).count();
        let (its, more) = left.split_at(n);
        left = more;
        let names: Vec<_> = its
            .iter()
            .map(|(_, part, name, _)| (*part, *name))
            .collect();
        let mut mounted = Mounted::of(engine, container, &names, stop)?;
        for (.., part) in its {
            let from = from.part(part)?;
            mounted.write(&mut Whole::of(Until { from, stop }), stop)?;
        }
        mounted.close()?;
    }
    // All of it is given to the disk by now: a folder by `into_folder`, a volume by its helper, whose engine hands that on.
    // Whoever writes down that it is in place has the disk write all it was given.
    Ok(left_out)
}

fn beside(at: &Path, word: &str) -> PathBuf {
    let mut name = at.as_os_str().to_owned();
    name.push(word);
    name.into()
}

fn gone(at: &Path) -> io::Result<()> {
    match doze_os::fs::remove_whole(at) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(io::Error::new(
            e.kind(),
            format!("{}: {e}", doze_os::fs::shown(at)),
        )),
        _ => Ok(()),
    }
}

/// Where the links at `at` lead, when it is one, though nothing be there: a run that was killed may have moved it aside.
fn where_it_is(at: &Path) -> PathBuf {
    let mut at = at.to_owned();
    for _ in 0..40 {
        match (fs::read_link(&at), at.parent()) {
            (Ok(to), Some(from)) => at = from.join(to),
            _ => break,
        }
    }
    at
}

fn into_folder(
    from: &Opened,
    part: Option<&Part>,
    at: &Path,
    stop: Stop<'_>,
) -> io::Result<Vec<LeftOut>> {
    // It may be a link to another disk: what it leads to is replaced, there.
    let at = &where_it_is(at);
    let (new, old) = (beside(at, ".restoring"), beside(at, ".replaced"));
    gone(&new)?;
    let mut left_out = Vec::new();
    if let Some(part) = part {
        doze_os::fs::create_private(&new)?;
        let from = from.part(part)?;
        left_out = folder::unpack(Whole::of(Until { from, stop }), &new)?;
        settled::tree(&new)?;
    }
    // With one there already, the folder itself is what a run before this one half put in place.
    gone(&old)?;
    match fs::rename(at, &old) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    if part.is_some() {
        fs::rename(new.join(folder::TOP), at)?;
    }
    // There is no such folder where nothing was and nothing comes.
    match at.parent().map_or(Ok(()), settled::folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    gone(&new)?;
    gone(&old)?;
    Ok(left_out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copy;
    use crate::manifest::{Block, FORMAT, Manifest};
    use crate::written::Written;

    fn engine() -> Engine {
        Engine {
            socket: "/nonexistent".into(),
            docker: "/nonexistent".into(),
            who: "a test",
        }
    }

    fn spot(block: &str, at: &Path) -> Spot {
        Spot {
            block: block.into(),
            part: folder::TOP.into(),
            place: Place::Folder(at.to_owned()),
        }
    }

    fn part() -> Part {
        Part {
            name: folder::TOP.into(),
            kind: "folder".into(),
            ..Part::default()
        }
    }

    #[test]
    fn a_folder_is_replaced_whole_and_again() {
        let dir = std::env::temp_dir().join(format!("dz-replace-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (kafka, none) = (dir.join("kafka"), dir.join("none"));
        fs::create_dir_all(&kafka).unwrap();
        fs::write(kafka.join("log"), "one").unwrap();
        let spots = [spot("kafka", &kafka), spot("none", &none)];
        let mut w = Written::begin(&dir.join("b.tar")).unwrap();
        let named = |name: &str| Block {
            name: name.into(),
            parts: vec![part()],
            ..Block::default()
        };
        let mut blocks = vec![named("kafka"), named("none")];
        copy::block(&engine(), &mut w, &mut blocks[0], &spots, &|| false).unwrap();
        w.finish(&Manifest {
            format: FORMAT,
            blocks,
            ..Manifest::default()
        })
        .unwrap();
        let from = Opened::at(&dir.join("b.tar")).unwrap();

        fs::write(kafka.join("log"), "two").unwrap();
        fs::write(kafka.join("more"), "").unwrap();
        fs::create_dir_all(&none).unwrap();
        // What a run that was killed left.
        fs::create_dir_all(dir.join("kafka.restoring/data/half")).unwrap();
        fs::create_dir_all(dir.join("kafka.replaced")).unwrap();
        for _ in 0..2 {
            assert!(
                replace(&engine(), &from, &spots, &|| false)
                    .unwrap()
                    .is_empty()
            );
            assert_eq!(fs::read_to_string(kafka.join("log")).unwrap(), "one");
            assert!(!kafka.join("more").exists() && !none.exists());
            assert_eq!(
                fs::read_dir(&dir).unwrap().count(),
                2,
                "nothing is left beside"
            );
        }
        // Told to stop, the old one is as it was.
        fs::write(kafka.join("log"), "three").unwrap();
        assert!(replace(&engine(), &from, &spots, &|| true).is_err());
        assert_eq!(fs::read_to_string(kafka.join("log")).unwrap(), "three");
        fs::remove_dir_all(&dir).unwrap();
    }
}
