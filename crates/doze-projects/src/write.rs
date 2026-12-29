//! Writing the record, as Go's `projects.Save` and `projects.Update` write it: the same bytes for the same record, so
//! a stack the Go doze and this one both use keeps one file whichever wrote it last.
//!
//! Go's bytes are `json.Marshal`'s: the fields in the struct's order (`schema`, `config`, then `name`, `last_up`,
//! `last_down`, `last_set` when set, then doze's own for a restart, which Go keeps as it keeps a newer doze's), strings with `<`, `>`, `&`, U+2028 and U+2029 escaped, times as RFC 3339 with
//! the nanoseconds trimmed and the offset they were read with. When the record has fields a newer doze wrote, Go
//! re-marshals through a map, so every key, ours and theirs, comes out sorted, and their values compacted. Then a
//! newline. The file is written beside the record and renamed over it, so a reader never sees half of one, and it is
//! created private (Go's `os.CreateTemp` makes it 0600).

use crate::record::{FILE_NAME, Project, SCHEMA, load};
use doze_order::Keyed;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// Loads the record in `dir`, applies `change`, and saves it (Go's `projects.Update`). One that cannot be read (another
/// user's, a disk that fails) is an error and stays as it is: it may say where taken-over data came from. One that is no
/// record is set aside as `project.json.bad` and a fresh one written, so one broken file does not warn on every run; when
/// it cannot even be set aside, the read's error is given and nothing is written.
pub fn update(dir: &Path, change: impl FnOnce(&mut Project)) -> Result<(), crate::Error> {
    let mut p = match load(dir) {
        Ok(Some(p)) => p,
        Ok(None) => Project::fresh(dir),
        Err(e @ crate::Error::Io(_)) => return Err(e),
        Err(e) => {
            if set_aside(&dir.join(FILE_NAME)).is_err() {
                return Err(e);
            }
            Project::fresh(dir)
        }
    };
    change(&mut p);
    save(dir, &p).map_err(crate::Error::Io)
}

/// Moves the broken record `file` out of the way: to `project.json.bad`, or beside the ones that are there, the first of
/// which is likely to hold the most.
fn set_aside(file: &Path) -> io::Result<()> {
    let name = |n: u32| match n {
        1 => file.with_file_name(format!("{FILE_NAME}.bad")),
        n => file.with_file_name(format!("{FILE_NAME}.bad-{n}")),
    };
    // A link that leads nowhere is there too.
    let free = |at: &std::path::PathBuf| std::fs::symlink_metadata(at).is_err();
    let to = (1..=99).map(name).find(free);
    std::fs::rename(file, to.ok_or(io::ErrorKind::AlreadyExists)?)
}

/// Writes `p` as the record in `dir`, atomically (Go's `projects.Save`). A newer doze's record keeps its version.
pub fn save(dir: &Path, p: &Project) -> io::Result<()> {
    let mut bytes = encode(p)?;
    bytes.push(b'\n');
    doze_os::fs::create_private(dir)?;
    whole(&dir.join(FILE_NAME), &bytes)
}

/// Writes `bytes` to `file` beside it first, so that whoever reads it, a power cut later too, finds all of it or what was
/// there.
pub(crate) fn whole(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let (Some(dir), Some(name)) = (file.parent(), file.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let tmp = dir.join(format!(
        "{}.{}-{}-{nanos}",
        name.to_string_lossy(),
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let written = doze_os::fs::write_private(&tmp, bytes)
        // On the disk before it takes the old one's place: a power cut must not leave an empty record.
        .and_then(|()| flushed(&tmp))
        .and_then(|()| std::fs::rename(&tmp, file))
        .and_then(|()| flushed_folder(dir));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// What the folder `dir` holds is on the disk. Windows cannot open a folder to flush it; its file system journals what is in
/// one.
pub(crate) fn flushed_folder(dir: &Path) -> io::Result<()> {
    if cfg!(unix) { flushed(dir) } else { Ok(()) }
}

/// What the file or folder at `path` holds is on the disk.
fn flushed(path: &Path) -> io::Result<()> {
    // Windows flushes only what is open for writing; elsewhere a folder cannot be opened so.
    let mut how = std::fs::OpenOptions::new();
    how.read(true).write(cfg!(windows));
    how.open(path)?.sync_all()
}

/// The record's bytes as Go's `json.Marshal` gives them (no newline). Fails only for a time Go cannot write either (a
/// year past 9999, an offset with seconds).
pub fn encode(p: &Project) -> io::Result<Vec<u8>> {
    let mut ours: Vec<(&str, String)> = vec![
        ("schema", p.schema.max(SCHEMA).to_string()),
        ("config", string(&p.config)),
    ];
    if !p.name.is_empty() {
        ours.push(("name", string(&p.name)));
    }
    let times = [
        ("last_up", p.last_up),
        ("last_down", p.last_down),
        ("shutdown_at", p.shutdown_at),
    ];
    for (key, t) in times {
        if let Some(t) = t {
            ours.push((key, time(t)?));
        }
    }
    if !p.last_set.is_empty() {
        let items: Vec<String> = p.last_set.iter().map(|s| string(s)).collect();
        ours.push(("last_set", format!("[{}]", items.join(","))));
    }
    let own = [("up_in", &p.up_in), ("not_back", &p.not_back)];
    let set = own.into_iter().filter(|(_, v)| !v.is_empty());
    ours.extend(set.map(|(k, v)| (k, string(v))));
    let ours = ours
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.into_bytes()));
    let pairs: Vec<(String, Vec<u8>)> = if p.extra.is_empty() {
        ours.collect()
    } else {
        // A newer doze's values are written as their bytes, compacted and escaped as Go's `json.RawMessage` is.
        let mut all: BTreeMap<String, Vec<u8>> = p
            .extra
            .iter()
            .map(|(k, v)| (k.clone(), go_escape(&compact(v.bytes()))))
            .keyed();
        all.extend(ours);
        all.into_iter().collect()
    };
    let mut out = vec![b'{'];
    for (n, (k, v)) in pairs.iter().enumerate() {
        if n > 0 {
            out.push(b',');
        }
        out.extend_from_slice(string(k).as_bytes());
        out.push(b':');
        out.extend_from_slice(v);
    }
    out.push(b'}');
    Ok(out)
}

/// A JSON string as Go writes it.
fn string(s: &str) -> String {
    let json = serde_json::to_string(s).unwrap_or_default();
    String::from_utf8_lossy(&go_escape(json.as_bytes())).into_owned()
}

/// A Go `time.Time` in JSON: RFC 3339 with the fraction's trailing zeros dropped (Go's `RFC3339Nano`).
fn time(t: OffsetDateTime) -> io::Result<String> {
    if !(0..=9999).contains(&t.year()) || t.offset().seconds_past_minute() != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{t}: not a time a record can hold"),
        ));
    }
    t.format(&Rfc3339)
        .map(|s| format!("\"{s}\""))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Escapes as Go's `json.Marshal` does beyond what serde_json does: `<`, `>`, `&`, U+2028 and U+2029, which in JSON
/// can only be inside strings. Other bytes, UTF-8 or not, pass as they are (Go's compact of a raw value keeps them).
fn go_escape(json: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(json.len());
    let mut i = 0;
    while let Some(&c) = json.get(i) {
        let sep = match json.get(i..i + 3) {
            Some([0xE2, 0x80, 0xA8]) => Some(&b"\\u2028"[..]),
            Some([0xE2, 0x80, 0xA9]) => Some(&b"\\u2029"[..]),
            _ => None,
        };
        if let Some(sep) = sep {
            out.extend_from_slice(sep);
            i += 3;
            continue;
        }
        match c {
            b'<' => out.extend_from_slice(b"\\u003c"),
            b'>' => out.extend_from_slice(b"\\u003e"),
            b'&' => out.extend_from_slice(b"\\u0026"),
            c => out.push(c),
        }
        i += 1;
    }
    out
}

/// A JSON value without the spaces between its tokens (Go compacts a raw value it writes).
fn compact(json: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(json.len());
    let (mut in_string, mut escaped) = (false, false);
    for &c in json {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == b'\\' {
                escaped = true;
            } else if c == b'"' {
                in_string = false;
            }
        } else if !matches!(c, b' ' | b'\t' | b'\n' | b'\r') {
            in_string = c == b'"';
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_keeps_what_is_inside_strings() {
        assert_eq!(
            compact(b" { \"a b\" : [ 1 , \"x\\\" y\xff\" ] }\n"),
            b"{\"a b\":[1,\"x\\\" y\xff\"]}"
        );
    }

    #[test]
    fn what_is_kept_for_a_restart_is_read_as_it_was_written() {
        let dir = tempfile::tempdir().unwrap();
        update(dir.path(), |p| {
            p.came_up(OffsetDateTime::UNIX_EPOCH, Some("b-1".into()));
            p.last_up = None;
            p.last_down = Some(OffsetDateTime::UNIX_EPOCH);
            p.ended_by_computer();
        })
        .unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert_eq!(
            text,
            "{\"schema\":1,\"config\":\"\",\"last_down\":\"1970-01-01T00:00:00Z\",\"shutdown_at\":\"1970-01-01T00:00:00Z\",\"up_in\":\"b-1\"}\n"
        );
        update(dir.path(), |p| p.left_down("b-2".into(), "why <not>")).unwrap();
        let p = load(dir.path()).unwrap().unwrap();
        assert_eq!((p.up_in.as_str(), p.not_back()), ("b-2", Some("why <not>")));
        assert!(p.is_ended_by_computer() && p.extra.is_empty());
        update(dir.path(), Project::ended_by_person).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert_eq!(
            text,
            "{\"schema\":1,\"config\":\"\",\"last_down\":\"1970-01-01T00:00:00Z\"}\n"
        );
    }

    #[test]
    fn escapes_what_go_escapes() {
        assert_eq!(
            string("<a&b>\u{2028}"),
            "\"\\u003ca\\u0026b\\u003e\\u2028\""
        );
    }
}
