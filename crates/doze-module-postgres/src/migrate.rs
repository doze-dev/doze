//! `migrate` (Go's `doze migrate`, `cmd/doze/migrate.go`): an instance's data moved to the major its block now
//! declares. PostgreSQL cannot read another major's data folder, so the data is dumped with the old major's server,
//! set aside (kept, never deleted), and restored into a fresh cluster made as the module makes one. The host has
//! stopped the instance; both majors' builds come through the host's downloads.
//!
//! Differences from Go: the servers are started and stopped with `pg_ctl` (it waits for them, on every system), and
//! the folder set aside is named for the major and the Unix time (`db.pg16-1794700000`) rather than a local date.

use crate::{Postgres, cluster, migrating, tool};
use doze_module::caps::Migrate;
use doze_module::proto::msg::error::{Error, ErrorKind};
use doze_module::proto::msg::instance::Toolchain;
use doze_module::proto::msg::run::Pin;
use doze_module::{Cx, Module, Result, help};
use std::path::{Path, PathBuf};

fn invalid(msg: String) -> Error {
    Error::new(ErrorKind::Invalid, msg)
}

/// The majors to move between: the data's and the declared one.
fn majors(name: &str, data: &Path, version: &str) -> Result<(String, String)> {
    let raw = std::fs::read_to_string(data.join("PG_VERSION")).map_err(|_| {
        invalid(format!(
            "{name} has no data yet ({}): there is nothing to move; it starts on the declared version",
            data.display()
        ))
    })?;
    let from = raw.trim().to_string();
    let to = version.split('.').next().unwrap_or_default().to_string();
    if from == to {
        return Err(invalid(format!(
            "{name} is already on Postgres {from}, the version doze.hcl declares; nothing to move"
        )));
    }
    Ok((from, to))
}

/// A short folder for the servers' sockets (a socket path must stay short) and their logs.
fn work_dir() -> Result<PathBuf> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir =
        std::env::temp_dir().join(format!("dzm-{}-{}", std::process::id(), nonce % 1_000_000));
    doze_os::fs::private_dir(&dir.join("s")).map_err(help::io_error("creating", &dir))?;
    Ok(dir)
}

/// A server on `data`, listening only on a socket in `work/s`, until [`stop`].
async fn start(tc: &Toolchain, data: &Path, work: &Path) -> Result<()> {
    let opts = format!(
        "-k {} -c listen_addresses= -p 5432",
        work.join("s").to_string_lossy()
    );
    let (d, l) = (data.to_string_lossy(), work.join("server.log"));
    let l = l.to_string_lossy();
    help::run_tool(
        &tool(tc, "pg_ctl"),
        &["-D", &d, "-o", &opts, "-l", &l, "-w", "-t", "120", "start"],
    )
    .await
    .map(drop)
    .map_err(|e| {
        let log = std::fs::read_to_string(work.join("server.log")).unwrap_or_default();
        Error::new(
            e.kind.unwrap_or(ErrorKind::Unavailable),
            format!("postgres did not start on {d}: {}\n{log}", e.message),
        )
    })
}

async fn stop(tc: &Toolchain, data: &Path) {
    let d = data.to_string_lossy();
    let _ = help::run_tool(&tool(tc, "pg_ctl"), &["-D", &d, "-m", "fast", "-w", "stop"]).await;
}

/// Runs `program` with `args`; whether it exited 0, and what it wrote to both streams.
async fn output(program: &Path, args: &[&str]) -> Result<(bool, String)> {
    let out = tokio::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(help::io_error("running", program))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok((out.status.success(), text))
}

/// The builds of `major` (the old data's), fetched through the host if this machine does not have them.
async fn old_build(
    cx: &Cx<<Postgres as Module>::Spec>,
    major: &str,
    target: &str,
) -> Result<Toolchain> {
    let full = cx.fetch().resolve_major("postgres", major).await?;
    let got = cx.fetch().ensure("postgres", &full, target, None).await?;
    Ok(Toolchain {
        engine: "postgres".into(),
        full,
        bin_dir: got.bin_dir,
        tools: std::collections::BTreeMap::new(),
    })
}

/// Step 1: the old data dumped with the old server, read by the new `pg_dumpall` (the newer tools read older
/// servers; the reverse is not promised).
async fn dump(old: &Toolchain, new: &Toolchain, data: &Path, work: &Path, to: &Path) -> Result<()> {
    start(old, data, work).await?;
    let (s, f) = (work.join("s"), to.to_string_lossy().into_owned());
    let s = s.to_string_lossy();
    let args = ["-h", &*s, "-p", "5432", "-U", "postgres", "-f", &f];
    let dumped = output(&tool(new, "pg_dumpall"), &args).await;
    stop(old, data).await;
    match dumped? {
        (true, _) => Ok(()),
        (false, said) => Err(Error::new(
            ErrorKind::Unavailable,
            format!("dumping failed; nothing was changed: {}", said.trim()),
        )),
    }
}

/// Steps 3 and 4: a fresh cluster on the new major, the dump restored into it; what psql said and how many statements
/// failed (the role postgres already exists, and that is expected).
async fn restore(
    new: &Toolchain,
    data: &Path,
    work: &Path,
    from: &Path,
) -> Result<(String, usize)> {
    cluster::initdb(new, data).await?;
    start(new, data, work).await?;
    let (s, f) = (work.join("s"), from.to_string_lossy().into_owned());
    let s = s.to_string_lossy();
    let args = [
        "-h", &*s, "-p", "5432", "-U", "postgres", "-d", "postgres", "-q", "-f", &f,
    ];
    let restored = output(&tool(new, "psql"), &args).await;
    stop(new, data).await;
    let (ok, said) = restored?;
    if !ok {
        return Err(Error::new(
            ErrorKind::Unavailable,
            format!("restoring failed: {}", said.trim()),
        ));
    }
    let errors = said
        .lines()
        .filter(|l| l.contains("ERROR:") && !l.contains("role \"postgres\" already exists"))
        .count();
    Ok((said, errors))
}

impl Migrate for Postgres {
    async fn migrate(&self, cx: &Cx<Self::Spec>, pins: &[Pin], target: &str) -> Result<String> {
        let (name, data) = (&cx.instance.name, PathBuf::from(&cx.instance.data_dir));
        // A move that did not finish is mended first: the data from before it goes back, and this move starts
        // from what the last one started from.
        if let Some(said) = crate::migrating::recover(name, &data)? {
            cx.log(2, said);
        }
        let (from, to) = majors(name, &data, &cx.instance.version)?;
        cx.log(
            2,
            format!("fetching Postgres {from} and {to} if this machine does not have them"),
        );
        let old = old_build(cx, &from, target).await?;
        let new = self.resolve(cx, pins, target).await?.toolchain;
        let work = work_dir()?;
        let parent = data.parent().unwrap_or(Path::new("."));
        let dumped = parent.join(format!("{name}-pg{from}-dump.sql"));
        cx.log(2, format!("reading {name}'s data with Postgres {from}"));
        let moved = move_data(&old, &new, &data, &work, &dumped, &from).await;
        let _ = std::fs::remove_dir_all(&work);
        let (kept, errors, said) = moved?;
        let mut out = format!(
            "{name} is on Postgres {to} now. The Postgres {from} data is kept at {}, and the dump at {}; delete them when you are sure.",
            kept.display(),
            dumped.display()
        );
        if errors > 0 {
            out.push_str(&format!(
                "\n{errors} statements did not restore (often an extension the new major does not have yet). What psql said:\n{}",
                said.trim()
            ));
        }
        Ok(out)
    }
}

/// Dump, set aside, restore; on a failure after the set-aside the old data goes back where it was. From before the
/// set-aside until the data folder is whole again, a note beside it says a move is under way (`migrating`).
async fn move_data(
    old: &Toolchain,
    new: &Toolchain,
    data: &Path,
    work: &Path,
    dumped: &Path,
    from: &str,
) -> Result<(PathBuf, usize, String)> {
    dump(old, new, data, work, dumped).await?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let name = data
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let kept = data.with_file_name(format!("{name}.pg{from}-{secs}"));
    let aside = |what: &str, e: &std::io::Error| {
        Error::new(
            ErrorKind::Unavailable,
            format!(
                "{what}: {e}; nothing was changed (the dump is at {})",
                dumped.display()
            ),
        )
    };
    migrating::begin(data, &kept, dumped, from).map_err(|e| aside("noting the move", &e))?;
    if let Err(e) = migrating::rename_kept(data, &kept) {
        let _ = migrating::finish(data);
        return Err(aside("setting the old data aside", &e));
    }
    let restored = restore(new, data, work, dumped).await;
    settle(restored, data, &kept, from)
}

/// The end of a move: restored, the cluster is marked done and the note goes; failed, the old data (on major
/// `from`) is put back and the note goes only if it was. The error says which happened.
fn settle(
    restored: Result<(String, usize)>,
    data: &Path,
    kept: &Path,
    from: &str,
) -> Result<(PathBuf, usize, String)> {
    let e = match restored {
        Ok((said, errors)) => {
            // Marked first: should the note then not go, the cluster is known for whole and never put aside for
            // the old data again.
            let marked = migrating::restored(data);
            return match migrating::finish(data) {
                Ok(()) => {
                    migrating::unmark(data);
                    Ok((kept.to_owned(), errors, said))
                }
                Err(why) => Err(note_stayed(data, kept, &why, marked.err())),
            };
        }
        Err(e) => e,
    };
    let after = match migrating::put_back(kept, data, from).and_then(|()| {
        migrating::finish(data).map_err(|e| format!("removing the note of the move: {e}"))
    }) {
        Ok(()) => "the old data is back where it was".to_owned(),
        Err(why) => format!(
            "and the old data, set aside at {}, could not be put back: {why}. Put right what this names and \
             run `doze migrate` for this instance again: it puts that data back and moves it again",
            kept.display()
        ),
    };
    Err(Error::new(
        e.kind.unwrap_or(ErrorKind::Unavailable),
        format!("{}; {after}", e.message),
    ))
}

/// The data is restored and the note of the move could not be removed: said, with what happens next.
fn note_stayed(
    data: &Path,
    kept: &Path,
    why: &std::io::Error,
    unmarked: Option<std::io::Error>,
) -> Error {
    let note = migrating::note(data);
    let next = match unmarked {
        None => "The next start removes it and starts on the restored data; nothing more is needed if it can"
            .to_owned(),
        Some(m) => format!(
            "The restored data could not be marked as whole either ({m}), so until then the instance will not \
             start, and `doze migrate` would put the old data back from {} and move it again",
            kept.display()
        ),
    };
    Error::new(
        ErrorKind::Unavailable,
        format!(
            "the data is restored on the new major, but the note of the move at {} could not be removed ({why}). \
             {next}",
            note.display()
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::majors;

    /// A restore that failed says what became of the old data: back, or where it still is. It used to say "back
    /// where it was" without looking at whether the put-back worked.
    #[test]
    fn a_failed_restore_says_whether_the_old_data_went_back() {
        use super::{Error, ErrorKind, migrating, settle};
        let root = std::env::temp_dir().join(format!("dz-pg-settle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (data, kept) = (root.join("db"), root.join("db.pg16-1"));
        let failed = || Err(Error::new(ErrorKind::Unavailable, "restoring failed: boom"));
        // The old data is aside and the restore left a part cluster: it goes back, and the note with it.
        let _ = std::fs::create_dir_all(kept.join("base"));
        let _ = std::fs::write(kept.join("PG_VERSION"), "16\n");
        let _ = std::fs::create_dir_all(data.join("base"));
        let _ = migrating::begin(&data, &kept, &root.join("dump.sql"), "16");
        let said = settle(failed(), &data, &kept, "16")
            .err()
            .map(|e| e.message)
            .unwrap_or_default();
        assert_eq!(
            said,
            "restoring failed: boom; the old data is back where it was"
        );
        assert!(data.join("base").is_dir() && !kept.exists());
        assert!(migrating::refuse_unfinished("db", &data).is_ok());
        // Nothing aside to put back (it was moved away meanwhile): said, and the note stays to refuse a start.
        let _ = migrating::begin(&data, &kept, &root.join("dump.sql"), "16");
        let said = settle(failed(), &data, &kept, "16")
            .err()
            .map(|e| e.message)
            .unwrap_or_default();
        assert!(said.contains("could not be put back"), "{said}");
        assert!(migrating::refuse_unfinished("db", &data).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A restore that ended well whose note cannot be removed is an error the person sees, not a silent success;
    /// and the cluster is marked, so the next start clears the note and starts on it.
    #[cfg(unix)]
    #[test]
    fn a_note_that_stays_after_a_good_restore_is_said() {
        use super::{migrating, settle};
        let root = std::env::temp_dir().join(format!("dz-pg-stayed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (data, kept) = (root.join("db"), root.join("db.pg16-1"));
        let _ = std::fs::create_dir_all(&kept);
        let _ = std::fs::create_dir_all(&data);
        let _ = std::fs::write(data.join("PG_VERSION"), "17\n");
        // A folder where the note is: removing it as a file fails.
        let _ = std::fs::create_dir_all(migrating::note(&data).join("x"));
        let said = settle(Ok((String::new(), 0)), &data, &kept, "16")
            .err()
            .map(|e| e.message)
            .unwrap_or_default();
        assert!(
            said.contains("is restored") && said.contains("could not be removed"),
            "{said}"
        );
        assert!(data.join("doze-migrated").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_majors_come_from_the_data_and_the_block() {
        let d = std::env::temp_dir().join(format!("dz-pg-majors-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::create_dir_all(&d);
        let err = |r: doze_module::Result<(String, String)>| {
            r.err().map(|e| e.message).unwrap_or_default()
        };
        assert!(err(majors("db", &d, "17")).starts_with("db has no data yet ("));
        let _ = std::fs::write(d.join("PG_VERSION"), "16\n");
        assert_eq!(
            err(majors("db", &d, "16.4")),
            "db is already on Postgres 16, the version doze.hcl declares; nothing to move"
        );
        assert_eq!(
            majors("db", &d, "17").ok(),
            Some(("16".to_string(), "17".to_string()))
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
