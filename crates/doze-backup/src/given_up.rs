//! The old data of some places given up by a person: no note is about them any longer, so nothing puts it back over what
//! comes to be there after. All of the notes about them are held before the first is changed, and one that cannot be changed
//! has the others as they were: a place that is given up in part would be neither barred nor whole.

use crate::Spot;
use crate::note::{self, Held, Note, Taken};
use std::path::Path;

/// The notes about the places, held, each with what is left of it.
#[derive(Debug)]
pub struct GivenUp(Vec<(Box<Held>, Note)>);

/// The old data of each place that is `its` is about to be given up. Nothing is changed before [`GivenUp::done`].
///
/// # Errors
/// Somebody replaces it, or puts it back, right now.
pub fn given_up(home: &Path, its: impl Fn(&Spot) -> bool) -> Result<GivenUp, String> {
    but(home, None, its)
}

/// The same, of all notes but the one at `mine`.
pub(crate) fn but(
    home: &Path,
    mine: Option<&Path>,
    its: impl Fn(&Spot) -> bool,
) -> Result<GivenUp, String> {
    let mut all = Vec::new();
    for (path, note) in note::readable(home) {
        if mine == Some(&path) || note.placed || !note.spots.iter().any(&its) {
            continue;
        }
        match note::taken(home, &path) {
            Taken::Is(held) => {
                let mut left = held.note.clone();
                left.spots.retain(|s| !its(s));
                all.push((held, left));
            }
            Taken::By(who) => return Err(who.said(&note, false)),
            // It was put back, or placed, a moment ago.
            Taken::Over => {}
        }
    }
    Ok(GivenUp(all))
}

impl GivenUp {
    /// It is given up. The backups with the old data stay where they are.
    ///
    /// # Errors
    /// A note cannot be written: they are all as they were.
    pub fn done(self) -> Result<(), String> {
        for (held, left) in &self.0 {
            let Err(why) = held.becomes(left) else {
                continue;
            };
            for (held, _) in &self.0 {
                // One that cannot be written now is most likely as it was: a note is replaced whole or not at all.
                let _ = held.becomes(&held.note);
            }
            return Err(why);
        }
        Ok(())
    }
}
