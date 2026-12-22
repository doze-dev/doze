#![allow(clippy::unwrap_used)]

use super::*;

fn chunk(size: u64, nanos: u32, offset: u64, bytes: &[u8]) -> FileChunk {
    FileChunk {
        path: "/f".into(),
        size,
        mtime_secs: 7,
        mtime_nanos: nanos,
        offset,
        bytes: bytes.to_vec(),
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("client-files-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_copy_is_named_beside_what_is_there() {
    let table = [
        ("hosts", 1, "hosts"),
        ("hosts", 2, "hosts (2)"),
        ("app.log", 3, "app (3).log"),
        (".profile", 2, ".profile (2)"),
        ("a.tar.gz", 2, "a.tar (2).gz"),
    ];
    for (name, n, said) in table {
        assert_eq!(candidate(name, n), said);
    }
}

#[test]
fn a_save_reads_piece_by_piece_and_says_when_it_took_another_name() {
    let dir = scratch("pieces");
    let whole = b"0123456789";
    let read = |at: u64| {
        let from = usize::try_from(at).unwrap();
        let piece = &whole[from..(from + 4).min(whole.len())];
        Ok(chunk(10, 0, at, piece))
    };
    let first = save(&dir, "data.bin", read).unwrap();
    assert_eq!(
        (first.name.as_str(), first.renamed, first.size),
        ("data.bin", false, 10)
    );
    assert_eq!(std::fs::read(dir.join("data.bin")).unwrap(), whole);
    // The name is taken now: the second copy stands beside the first, which is as it was.
    let second = save(&dir, "data.bin", read).unwrap();
    assert_eq!(
        (second.name.as_str(), second.renamed),
        ("data (2).bin", true)
    );
    assert_eq!(std::fs::read(dir.join("data.bin")).unwrap(), whole);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_that_changes_between_pieces_or_a_refused_read_leaves_no_copy() {
    let dir = scratch("changed");
    // The second piece carries another time: the file was written to in between.
    let changed = |at: u64| Ok(chunk(8, u32::from(at > 0), at, b"abcd"));
    assert_eq!(save(&dir, "log", changed), Err(NotSaved::Changed));
    let refused = |at: u64| match at {
        0 => Ok(chunk(8, 0, 0, b"abcd")),
        _ => Err(Fault::new(ErrorCode::Internal, "input/output error")),
    };
    let why = save(&dir, "log", refused).unwrap_err();
    assert!(matches!(why, NotSaved::Engine(f) if f.message == "input/output error"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    let missing = dir.join("not-there");
    let whole = |_: u64| Ok(chunk(4, 0, 0, b"abcd"));
    assert!(matches!(
        save(&missing, "log", whole),
        Err(NotSaved::Disk(_))
    ));
    let _ = std::fs::remove_dir_all(&dir);
}
