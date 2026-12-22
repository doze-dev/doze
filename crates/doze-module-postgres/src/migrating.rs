//! The note that says a move to another major is under way: `<data>.migrating`, beside the data folder.
//!
//! A migration sets the old data aside and restores a dump into a fresh cluster. If the module, the daemon or the
//! machine stops in between, the data folder is either gone or a cluster that is only part restored, and it carries
//! the new major's `PG_VERSION`: with nothing else on disk the next start would make an empty cluster, or serve the
//! half-restored one, without a word. The note is written before the old data moves and removed only once the data
//! folder is whole again (restored, or the old data put back). While it is there the instance does not start, and
//! the refusal names the one command that mends it: `doze migrate` again, which first puts the old data back
//! ([`recover`]). Only when the data set aside is no longer where the note says does a person have to choose.

use doze_module::Result;
use doze_module::proto::msg::error::{Error, ErrorKind};
use std::path::{Path, PathBuf};

/// Where the note for the data folder `data` is.
pub(crate) fn note(data: &Path) -> PathBuf {
    let name = data
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    data.with_file_name(format!("{name}.migrating"))
}

/// Writes the note: where the old data is being set aside, where the dump is, and the major the data is on, a
/// line each.
///
/// The note is on disk whole before this returns (written beside, flushed, renamed into place, the folder flushed):
/// the old data moves only after it, so a crash never leaves the data moved and the note empty.
pub(crate) fn begin(data: &Path, kept: &Path, dumped: &Path, from: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let text = format!("{}\n{}\n{from}\n", kept.display(), dumped.display());
    let at = note(data);
    let part = at.with_extension("migrating.part");
    let mut f = std::fs::File::create(&part)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&part, &at)?;
    flush_folder(&at)
}

/// Renames `from` to `to` and flushes the folder they are in, so the move is on disk before the next step.
pub(crate) fn rename_kept(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)?;
    flush_folder(to)
}

/// Flushes the folder `path` is in. Where a folder cannot be opened to flush (Windows), the rename is as durable
/// as that system makes it.
fn flush_folder(path: &Path) -> std::io::Result<()> {
    let Some(folder) = path.parent() else {
        return Ok(());
    };
    match std::fs::File::open(folder) {
        Ok(f) if cfg!(unix) => f.sync_all(),
        _ => Ok(()),
    }
}

/// What a note says. A note with nothing usable in it (one an interrupted write left) says none of it.
struct Noted {
    kept: Option<PathBuf>,
    dumped: Option<String>,
    from: String,
}

/// The note of `data`, if there is one. A note that cannot be read is an error: it is never taken for "no
/// migration".
fn noted(name: &str, data: &Path) -> Result<Option<Noted>> {
    let at = note(data);
    let text = match std::fs::read_to_string(&at) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(Error::new(
                ErrorKind::Unavailable,
                format!("{name}: reading {}: {e}", at.display()),
            ));
        }
    };
    let mut lines = text.lines().map(str::trim);
    let mut line = || lines.next().filter(|l| !l.is_empty()).map(str::to_owned);
    let (kept, dumped, from) = (line(), line(), line());
    Ok(Some(Noted {
        // A note that names where the old data went but not its dump is no note at all.
        kept: kept.filter(|_| dumped.is_some()).map(PathBuf::from),
        dumped,
        from: from.unwrap_or_default(),
    }))
}

/// Where an unfinished move left things.
#[derive(Debug, PartialEq, Eq)]
enum Left {
    /// Neither the data folder nor the data set aside is there (a reset, or the person cleared them): the note
    /// guards nothing.
    Nothing,
    /// The old data is whole where it was set aside; the data folder is gone or only part restored.
    Aside,
    /// The old data never moved: it is still the data folder, on its old major.
    NotMoved,
    /// The data set aside is not where the note says, and the data folder is not the old data.
    Lost,
}

fn left(n: &Noted, data: &Path) -> Left {
    let Some(kept) = &n.kept else {
        // The note says nothing. It is written whole before the old data moves, so the data never moved: a
        // cluster in the data folder is that data. With no cluster there, nothing is known.
        return if data.join("PG_VERSION").is_file() {
            Left::NotMoved
        } else {
            Left::Lost
        };
    };
    if matches!(kept.try_exists(), Ok(true)) {
        return Left::Aside;
    }
    if !gone(kept) {
        // It cannot be looked at: not known to be gone, so nothing is decided on it.
        return Left::Lost;
    }
    if gone(data) {
        return Left::Nothing;
    }
    let on = std::fs::read_to_string(data.join("PG_VERSION")).unwrap_or_default();
    if !n.from.is_empty() && on.trim() == n.from {
        Left::NotMoved
    } else {
        Left::Lost
    }
}

/// How to start empty, whatever else is so: the last way out of every refusal here. Nothing but the note and what
/// is in the data folder goes; the data set aside and the dump stay until a person deletes them.
fn start_empty(name: &str, data: &Path) -> String {
    format!(
        "To start {name} empty instead: `doze reset {name}`, then `rm '{}'`, and start it",
        note(data).display()
    )
}

fn unavailable(name: &str, what: &str, why: &dyn std::fmt::Display) -> Error {
    Error::new(ErrorKind::Unavailable, format!("{name}: {what}: {why}"))
}

/// What to do when the data set aside cannot be found or looked at: every way on, each a command or two, and
/// what is safe. A path the note does not hold is described, never printed as a blank.
fn lost(name: &str, n: &Noted, data: &Path) -> Error {
    let beside = data.parent().unwrap_or(Path::new(".")).display();
    let (kept, back) = match &n.kept {
        Some(kept) => (
            format!(
                "the data from before it cannot be found at {}",
                kept.display()
            ),
            format!(
                "If you moved that folder, or it cannot be read, put it back at {} and run `doze migrate {name}`",
                kept.display()
            ),
        ),
        None => (
            "the note of it does not say where the data from before it went".to_owned(),
            format!(
                "Look in {beside} for a folder named {name}.pg<major>-<number>: if it is there, move it to {} and \
                 start {name}",
                data.display()
            ),
        ),
    };
    let dump = match &n.dumped {
        Some(dumped) => format!("its dump is at {dumped} (`psql -f` loads it)"),
        None => format!("its dump, if one was made, is {beside}/{name}-pg<major>-dump.sql"),
    };
    Error::new(
        ErrorKind::Invalid,
        format!(
            "{name}: a move of its data to another Postgres major did not finish, and {kept}. doze deletes \
             nothing here until you choose; what is at {} now may be only part restored, and {dump}. {back}. {}",
            data.display(),
            start_empty(name, data)
        ),
    )
}

/// Mends an unfinished move before another begins: the old data goes back where it was (what a part restore left
/// is removed, never the data set aside) and the note goes. Says what it did, for the log; nothing when there was
/// no note.
pub(crate) fn recover(name: &str, data: &Path) -> Result<Option<String>> {
    let Some(n) = noted(name, data)? else {
        return Ok(None);
    };
    let said = match left(&n, data) {
        Left::Lost => return Err(lost(name, &n, data)),
        Left::Nothing => None,
        Left::NotMoved => Some("an earlier move stopped before it changed anything".to_owned()),
        Left::Aside => {
            let kept = n.kept.as_deref().unwrap_or(data);
            put_back(kept, data)
                .map_err(|why| unavailable(name, "putting the old data back", &why))?;
            Some(format!(
                "an earlier move did not finish: put the data from before it back from {}",
                kept.display()
            ))
        }
    };
    finish(data).map_err(|e| unavailable(name, "removing the note of the move", &e))?;
    Ok(said)
}

/// The data folder is whole again: the note goes.
pub(crate) fn finish(data: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(note(data)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Refuses a start while a move of `name`'s data did not finish, and says the one command that mends it.
pub(crate) fn refuse_unfinished(name: &str, data: &Path) -> Result<()> {
    let Some(n) = noted(name, data)? else {
        return Ok(());
    };
    match left(&n, data) {
        Left::Nothing => {
            finish(data).map_err(|e| unavailable(name, "removing the note of the move", &e))
        }
        Left::Lost => Err(lost(name, &n, data)),
        // A note that says nothing beside a whole cluster: the move stopped before anything moved. It goes, and
        // the instance starts on its data.
        Left::NotMoved if n.kept.is_none() => {
            finish(data).map_err(|e| unavailable(name, "removing the note of the move", &e))
        }
        Left::NotMoved => Err(Error::new(
            ErrorKind::Invalid,
            format!(
                "{name}: a move of its data to another Postgres major stopped before it changed anything; the \
                 data at {} is whole. Run `doze migrate {name}` to move it now",
                data.display()
            ),
        )),
        Left::Aside => Err(Error::new(
            ErrorKind::Invalid,
            format!(
                "{name}: a move of its data to another Postgres major did not finish. Nothing is lost: the data \
                 from before the move is whole at {}, and its dump is at {}. To go on with the move, run `doze \
                 migrate {name}`: it puts that data back and moves it again, removing only the part-restored \
                 copy at {}. {}; the data from before the move stays where it is until you delete it",
                n.kept.as_deref().unwrap_or(data).display(),
                n.dumped.as_deref().unwrap_or_default(),
                data.display(),
                start_empty(name, data)
            ),
        )),
    }
}

/// Whether nothing is at `path`. A path that cannot be looked at is not gone.
fn gone(path: &Path) -> bool {
    matches!(path.try_exists(), Ok(false))
}

/// Puts the old data back where it was after a failed restore: what the restore left goes, the folder set aside
/// returns. Says what failed, so the caller never claims a put-back that did not happen.
pub(crate) fn put_back(kept: &Path, data: &Path) -> std::result::Result<(), String> {
    // What the restore left is removed only when the old data is there to take its place.
    if !matches!(kept.try_exists(), Ok(true)) {
        return Err(format!("nothing was found at {}", kept.display()));
    }
    match std::fs::remove_dir_all(data) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!(
                "removing what the restore left at {}: {e}",
                data.display()
            ));
        }
        _ => {}
    }
    rename_kept(kept, data)
        .map_err(|e| format!("moving {} back to {}: {e}", kept.display(), data.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dz-pg-migrating-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap_or_default();
        d
    }

    #[test]
    fn an_unfinished_move_is_refused_until_its_note_goes() {
        let root = folder("note");
        let data = root.join("db");
        assert!(
            refuse_unfinished("db", &data).is_ok(),
            "no note, no refusal"
        );
        let kept = root.join("db.pg16-1");
        std::fs::create_dir_all(&kept).unwrap_or_default();
        begin(&data, &kept, &root.join("db-pg16-dump.sql"), "16").unwrap_or_default();
        let said = refuse_unfinished("db", &data)
            .err()
            .map(|e| e.message)
            .unwrap_or_default();
        assert!(said.contains("did not finish"), "{said}");
        assert!(said.contains("run `doze migrate db`"), "{said}");
        assert!(
            said.contains("db.pg16-1") && said.contains("db-pg16-dump.sql"),
            "{said}"
        );
        finish(&data).unwrap_or_default();
        assert!(refuse_unfinished("db", &data).is_ok());
        assert!(finish(&data).is_ok(), "a note already gone is no error");
        // After a reset took the data and the person the old copy, the note guards nothing and goes by itself.
        begin(&data, &kept, &root.join("db-pg16-dump.sql"), "16").unwrap_or_default();
        std::fs::remove_dir_all(&kept).unwrap_or_default();
        assert!(refuse_unfinished("db", &data).is_ok());
        assert!(!note(&data).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_note_that_cannot_be_read_is_not_taken_for_none() {
        let root = folder("unreadable");
        let data = root.join("db");
        // A folder where the note should be: the read fails, and not with "not found".
        std::fs::create_dir_all(note(&data)).unwrap_or_default();
        assert!(refuse_unfinished("db", &data).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `doze migrate` again is the one command: it puts the old data back over a part restore and clears the
    /// note, so the move can be made again and the instance is never left needing folders moved by hand.
    #[test]
    fn migrating_again_puts_the_old_data_back_first() {
        let root = folder("recover");
        let (data, kept) = (root.join("db"), root.join("db.pg16-1"));
        assert_eq!(
            recover("db", &data).ok(),
            Some(None),
            "no note, nothing done"
        );
        // Stopped after the set-aside, with a part restore on the new major.
        std::fs::create_dir_all(&kept).unwrap_or_default();
        std::fs::write(kept.join("PG_VERSION"), "16\n").unwrap_or_default();
        std::fs::create_dir_all(&data).unwrap_or_default();
        std::fs::write(data.join("PG_VERSION"), "17\n").unwrap_or_default();
        begin(&data, &kept, &root.join("dump.sql"), "16").unwrap_or_default();
        let said = recover("db", &data).ok().flatten().unwrap_or_default();
        assert!(said.contains("put the data from before it back"), "{said}");
        let on = std::fs::read_to_string(data.join("PG_VERSION")).unwrap_or_default();
        assert_eq!(on, "16\n");
        assert!(!kept.exists() && !note(&data).exists());
        // Stopped between the note and the set-aside: the data never moved, and only the note goes.
        begin(&data, &kept, &root.join("dump.sql"), "16").unwrap_or_default();
        let said = refuse_unfinished("db", &data)
            .err()
            .map(|e| e.message)
            .unwrap_or_default();
        assert!(
            said.contains("is whole") && said.contains("`doze migrate db`"),
            "{said}"
        );
        assert!(recover("db", &data).is_ok_and(|s| s.is_some()));
        assert!(data.join("PG_VERSION").is_file() && !note(&data).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A crash while the note was being written left it empty (as a plain write could): beside a whole cluster that
    /// means the move stopped before anything moved, so the note goes and the instance starts; an intact database is
    /// never refused, and nobody is told to reset it. With no cluster there nothing is known, and the refusal
    /// describes what to look for without printing a path it does not have.
    #[test]
    fn an_empty_note_beside_a_whole_cluster_is_cleared() {
        let root = folder("blank");
        let data = root.join("db");
        std::fs::create_dir_all(&data).unwrap_or_default();
        std::fs::write(data.join("PG_VERSION"), "16\n").unwrap_or_default();
        for blank in ["", "\n", "/somewhere/db.pg16-1\n"] {
            std::fs::write(note(&data), blank).unwrap_or_default();
            assert!(refuse_unfinished("db", &data).is_ok(), "{blank:?}");
            assert!(!note(&data).exists(), "{blank:?}");
            std::fs::write(note(&data), blank).unwrap_or_default();
            assert!(recover("db", &data).is_ok(), "{blank:?}");
            assert!(!note(&data).exists() && data.join("PG_VERSION").is_file());
        }
        std::fs::remove_file(data.join("PG_VERSION")).unwrap_or_default();
        std::fs::write(note(&data), "").unwrap_or_default();
        let said = refuse_unfinished("db", &data)
            .err()
            .map(|e| e.message)
            .unwrap_or_default();
        assert!(!said.contains('?'), "{said}");
        assert!(
            said.contains("db.pg<major>-<number>") && said.contains("To start db empty"),
            "{said}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Every refusal names every way out, starting empty among them: after `doze reset` took the data folder, the
    /// person wants an empty database and not the old data back.
    #[test]
    fn every_refusal_says_how_to_start_empty() {
        let root = folder("ways");
        let (data, kept) = (root.join("db"), root.join("db.pg16-1"));
        std::fs::create_dir_all(&kept).unwrap_or_default();
        begin(&data, &kept, &root.join("dump.sql"), "16").unwrap_or_default();
        assert!(!note(&data).with_extension("migrating.part").exists());
        let aside = refuse_unfinished("db", &data)
            .err()
            .map(|e| e.message)
            .unwrap_or_default();
        let rm = format!("`rm '{}'`", note(&data).display());
        for way in ["`doze migrate db`", "`doze reset db`", rm.as_str()] {
            assert!(aside.contains(way), "{way}: {aside}");
        }
        assert!(aside.contains("stays where it is"), "{aside}");
        // Removing the note is all starting empty takes: the data set aside is untouched.
        std::fs::remove_file(note(&data)).unwrap_or_default();
        assert!(refuse_unfinished("db", &data).is_ok());
        assert!(kept.is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The data set aside is gone and the data folder is a part restore: nothing is touched, and both ways on
    /// are named.
    #[test]
    fn a_move_whose_old_data_cannot_be_found_touches_nothing() {
        let root = folder("lost");
        let (data, kept) = (root.join("db"), root.join("db.pg16-1"));
        std::fs::create_dir_all(&data).unwrap_or_default();
        std::fs::write(data.join("PG_VERSION"), "17\n").unwrap_or_default();
        begin(&data, &kept, &root.join("dump.sql"), "16").unwrap_or_default();
        for said in [
            recover("db", &data).err(),
            refuse_unfinished("db", &data).err(),
        ] {
            let said = said.map(|e| e.message).unwrap_or_default();
            assert!(said.contains("`rm '") && !said.contains('?'), "{said}");
            assert!(
                said.contains("`doze migrate db`") && said.contains("`doze reset db`"),
                "{said}"
            );
        }
        assert!(data.join("PG_VERSION").is_file() && note(&data).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_put_back_says_whether_it_happened() {
        let root = folder("back");
        let (data, kept) = (root.join("db"), root.join("db.pg16-1"));
        std::fs::create_dir_all(&kept).unwrap_or_default();
        std::fs::write(kept.join("PG_VERSION"), "16\n").unwrap_or_default();
        std::fs::create_dir_all(data.join("base")).unwrap_or_default();
        assert_eq!(put_back(&kept, &data), Ok(()));
        assert_eq!(
            std::fs::read_to_string(data.join("PG_VERSION"))
                .ok()
                .as_deref(),
            Some("16\n")
        );
        // Nothing set aside to put back: said, not passed over.
        let why = put_back(&kept, &data).err().unwrap_or_default();
        assert!(why.starts_with("nothing was found at "), "{why}");
        assert!(data.join("PG_VERSION").is_file(), "what is there stays");
        let _ = std::fs::remove_dir_all(&root);
    }
}
