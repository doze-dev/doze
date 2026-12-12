#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use doze_containers_client::control::{DirListing, FileChunk};
use doze_containers_client::{ErrorCode, Fault};
use doze_containers_view::files::NoText;

use super::*;

fn chunk(size: u64, offset: u64, bytes: &[u8]) -> FileChunk {
    FileChunk {
        path: "/f".into(),
        size,
        mtime_secs: 7,
        mtime_nanos: 0,
        offset,
        bytes: bytes.to_vec(),
    }
}

fn fault(code: ErrorCode, message: &str) -> Fault {
    Fault::new(code, message)
}

#[test]
fn every_answer_of_a_preview_reads_one_way() {
    let big = u64::from(PREVIEW_MOST) + 1;
    let table: Vec<(Result<FileChunk, Fault>, Preview)> = vec![
        (Ok(chunk(6, 0, b"hello\n")), Preview::Text("hello\n".into())),
        (Ok(chunk(0, 0, b"")), Preview::NoText(NoText::Empty)),
        (
            Ok(chunk(3, 0, &[b'a', 0, b'b'])),
            Preview::NoText(NoText::Binary),
        ),
        (
            Ok(chunk(2, 0, &[0xff, 0xfe])),
            Preview::NoText(NoText::Binary),
        ),
        (
            Ok(chunk(big, 0, b"a")),
            Preview::NoText(NoText::TooBig(big)),
        ),
        // A file that grew past what was read is not shown cut.
        (Ok(chunk(9, 0, b"abc")), Preview::NoText(NoText::TooBig(9))),
        (
            Err(fault(ErrorCode::Invalid, "/dev/null is not a regular file")),
            Preview::NoText(NoText::NotAFile),
        ),
        (
            Err(fault(
                ErrorCode::Conflict,
                "the containers VM is asleep: wake it",
            )),
            Preview::Asleep,
        ),
        (
            Err(fault(
                ErrorCode::Invalid,
                "a frame that does not parse: unknown variant `container.read`",
            )),
            Preview::TooOld,
        ),
        (
            Err(fault(
                ErrorCode::NotFound,
                "Could not find the file /f in container web",
            )),
            Preview::Failed("Could not find the file /f in container web".into()),
        ),
        (
            Err(fault(ErrorCode::Conflict, "something else")),
            Preview::Failed("something else".into()),
        ),
    ];
    for (answer, shown) in table {
        assert_eq!(previewed(answer.clone()), shown, "{answer:?}");
    }
}

#[test]
fn every_answer_of_a_listing_reads_one_way() {
    let l = DirListing {
        path: "/".into(),
        entries: Vec::new(),
        total: 0,
    };
    assert_eq!(listed(Ok(l.clone())), Listed::Shown(l));
    let asleep = fault(ErrorCode::Conflict, "the containers VM is asleep: wake it");
    assert_eq!(listed(Err(asleep)), Listed::Asleep);
    let old = fault(
        ErrorCode::Invalid,
        "unknown variant `container.files`, expected one of",
    );
    assert_eq!(listed(Err(old)), Listed::TooOld);
    let gone = fault(ErrorCode::Invalid, "/etc/hosts is not a directory");
    assert_eq!(
        listed(Err(gone)),
        Listed::Failed("/etc/hosts is not a directory".into())
    );
}

#[test]
fn the_path_bar_starts_at_the_container_and_opens_each_folder() {
    let said = |path: &str| {
        crumbs("web", path)
            .into_iter()
            .map(|c| format!("{}={}", c.label, c.path))
            .collect::<Vec<_>>()
    };
    assert_eq!(said("/"), ["web=/"]);
    assert_eq!(said("/usr/lib/"), ["web=/", "usr=/usr", "lib=/usr/lib"]);
    assert_eq!(child("/", "etc"), "/etc");
    assert_eq!(child("/etc/", "hosts"), "/etc/hosts");
    assert_eq!(
        (base("/etc/hosts"), base("/"), base("/a/..")),
        ("hosts", "file", "a")
    );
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

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("desk-files-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_save_reads_part_by_part_and_never_overwrites() {
    let dir = scratch("save");
    let whole: Vec<u8> = (0..=255u8).cycle().take(10_000).collect();
    let read = |at: u64| {
        let from = usize::try_from(at).unwrap();
        let to = (from + 4096).min(whole.len());
        Ok(chunk(whole.len() as u64, at, &whole[from..to]))
    };
    assert_eq!(
        save(&dir, "data.bin", read).unwrap(),
        ("data.bin".into(), 10_000)
    );
    assert_eq!(save(&dir, "data.bin", read).unwrap().0, "data (2).bin");
    assert_eq!(std::fs::read(dir.join("data (2).bin")).unwrap(), whole);
    let empty = save(&dir, "empty", |_| Ok(chunk(0, 0, b""))).unwrap();
    assert_eq!(empty, ("empty".into(), 0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_save_of_a_file_that_changes_or_fails_leaves_nothing() {
    let dir = scratch("changed");
    let mut calls = 0;
    let changing = |at: u64| {
        calls += 1;
        let mut c = chunk(8, at, b"abcd");
        c.mtime_nanos = calls;
        Ok(c)
    };
    assert_eq!(
        save(&dir, "log", changing).unwrap_err(),
        doze_containers_view::files::CHANGED
    );
    let failing = |at: u64| {
        if at == 0 {
            Ok(chunk(8, 0, b"abcd"))
        } else {
            Err(fault(ErrorCode::NotFound, "gone"))
        }
    };
    assert_eq!(save(&dir, "log", failing).unwrap_err(), "gone");
    assert!(save(&dir, "log", |_| Err(fault(ErrorCode::Conflict, "asleep"))).is_err());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing left");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_boards_tree_shows_every_kind_of_preview() {
    let root = fixture::listing("/").unwrap();
    let names: Vec<_> = root.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["app", "bin", "etc", "tmp", "usr", "var"]);
    let preview = |p: &str| previewed(fixture::read(p, 0, PREVIEW_MOST));
    assert!(matches!(preview("/app/server.js"), Preview::Text(t) if t.contains("listen(port")));
    assert_eq!(preview("/app/logo.png"), Preview::NoText(NoText::Binary));
    assert_eq!(
        preview("/app/data.db"),
        Preview::NoText(NoText::TooBig(48_234_496))
    );
    assert_eq!(
        fixture::listing("/nope").unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(fixture::listing("/app/").unwrap().path, "/app");
}
