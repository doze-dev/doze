//! The note that says a move to another major is under way: `<data>.migrating`, beside the data folder.
//!
//! A migration sets the old data aside and restores a dump into a fresh cluster. If the module, the daemon or the
//! machine stops in between, the data folder is either gone or a cluster that is only part restored, and it carries
//! the new major's `PG_VERSION`: with nothing else on disk the next start would make an empty cluster, or serve the
//! half-restored one, without a word. The note is written before the old data moves and removed only once the data
//! folder is whole again (restored, or the old data put back). While it is there the instance does not start and is
//! not migrated again; the refusal says where the old data and the dump are.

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

/// Writes the note: where the old data is being set aside and where the dump is, a line each.
pub(crate) fn begin(data: &Path, kept: &Path, dumped: &Path) -> std::io::Result<()> {
    let text = format!("{}\n{}\n", kept.display(), dumped.display());
    std::fs::write(note(data), text)
}

/// The data folder is whole again: the note goes.
pub(crate) fn finish(data: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(note(data)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Refuses while a migration of `name`'s data did not finish. A note that cannot be read is a refusal too: it is
/// never taken for "no migration".
pub(crate) fn refuse_unfinished(name: &str, data: &Path) -> Result<()> {
    let at = note(data);
    let text = match std::fs::read_to_string(&at) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => {
            return Err(Error::new(
                ErrorKind::Unavailable,
                format!("{name}: reading {}: {e}", at.display()),
            ));
        }
    };
    let mut lines = text.lines();
    let (kept, dumped) = (lines.next().unwrap_or("?"), lines.next().unwrap_or("?"));
    // Both the data folder and the data set aside are gone (a reset, or the person cleared them): the note has
    // nothing left to guard, and the instance starts fresh.
    if gone(data) && gone(Path::new(kept)) {
        return finish(data).map_err(|e| {
            Error::new(
                ErrorKind::Unavailable,
                format!("{name}: removing {}: {e}", at.display()),
            )
        });
    }
    Err(Error::new(
        ErrorKind::Invalid,
        format!(
            "{name}: a move of its data to another Postgres major did not finish, so {} may be missing or only part \
             restored. The data from before the move is at {kept} and its dump at {dumped}. To go back: remove {}, \
             move {kept} to {}, and delete {}. Then start it, or run `doze migrate {name}` again",
            data.display(),
            data.display(),
            data.display(),
            at.display()
        ),
    ))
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
    std::fs::rename(kept, data)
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
        begin(&data, &kept, &root.join("db-pg16-dump.sql")).unwrap_or_default();
        let said = refuse_unfinished("db", &data)
            .err()
            .map(|e| e.message)
            .unwrap_or_default();
        assert!(said.contains("did not finish"), "{said}");
        assert!(
            said.contains("db.pg16-1") && said.contains("db-pg16-dump.sql"),
            "{said}"
        );
        finish(&data).unwrap_or_default();
        assert!(refuse_unfinished("db", &data).is_ok());
        assert!(finish(&data).is_ok(), "a note already gone is no error");
        // After a reset took the data and the person the old copy, the note guards nothing and goes by itself.
        begin(&data, &kept, &root.join("db-pg16-dump.sql")).unwrap_or_default();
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
