#![allow(clippy::unwrap_used)]

use super::*;
use doze_containers_client::ErrorCode;

fn chunk(size: u64, nanos: u32, bytes: &[u8]) -> FileChunk {
    FileChunk {
        path: "/var/log/app.log".into(),
        size,
        mtime_secs: 7,
        mtime_nanos: nanos,
        offset: 0,
        bytes: bytes.to_vec(),
    }
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("top-files-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn said(msg: Msg) -> (bool, String) {
    match msg {
        Msg::Said(what) => (true, what),
        Msg::Refused(why) => (false, why),
        other => panic!("{other:?}"),
    }
}

const FILE: (&str, &str) = ("shop-api-1", "/var/log/app.log");

#[test]
fn a_save_says_where_the_copy_is_and_never_writes_over_one() {
    let dir = scratch("save");
    let whole = |_: u64| Ok(chunk(4, 0, b"abcd"));
    let (ok, first) = said(save_into(&dir, FILE, whole));
    assert!(ok && first.starts_with("saved app.log to ") && first.ends_with("· 4 B"));
    let (ok, second) = said(save_into(&dir, FILE, whole));
    assert!(ok, "{second}");
    assert!(second.starts_with("saved as app (2).log in "));
    assert!(second.ends_with("app.log is there already and was not written over"));
    assert_eq!(std::fs::read(dir.join("app.log")).unwrap(), b"abcd");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_save_that_cannot_be_whole_leaves_nothing_and_says_why() {
    let dir = scratch("refused");
    // Another time on the second piece: it was written to while it was read.
    let mut reads = 0;
    let changing = |_: u64| {
        reads += 1;
        Ok(chunk(8, reads - 1, b"abcd"))
    };
    let (ok, why) = said(save_into(&dir, FILE, changing));
    assert!(!ok && why == said::CHANGED, "{why}");
    let asleep = |_: u64| {
        Err(Fault::new(
            ErrorCode::Conflict,
            "the containers VM is asleep: wake it to browse its files",
        ))
    };
    let (ok, why) = said(save_into(&dir, FILE, asleep));
    assert!(!ok && why.contains("wake it to browse the files of shop-api-1"));
    let denied = |_: u64| Err(Fault::new(ErrorCode::Internal, "permission denied"));
    assert_eq!(
        said(save_into(&dir, FILE, denied)),
        (false, "permission denied".into())
    );
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    let (ok, why) = said(save_into(&dir.join("gone"), FILE, |_| {
        Ok(chunk(1, 0, b"a"))
    }));
    assert!(!ok && why.starts_with("app.log could not be saved: "));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_of_this_machine_is_read_whole_or_says_why_not() {
    let dir = scratch("host");
    let file = dir.join("compose.yaml");
    std::fs::write(&file, "services:\n  web:\n    image: nginx\n").unwrap();
    assert!(host_text(&file).unwrap().starts_with("services:"));
    let missing = host_text(&dir.join("gone.yaml")).unwrap_err();
    assert!(!missing.is_empty());
    let most = usize::try_from(doze_containers_view::top::stack::FILE_MOST).unwrap();
    std::fs::write(&file, vec![b'a'; most + 1]).unwrap();
    assert!(
        host_text(&file)
            .unwrap_err()
            .starts_with("it is 1.0 MB, larger than")
    );
    // One that has no end is not begun.
    if cfg!(unix) {
        assert_eq!(
            host_text(Path::new("/dev/zero")).unwrap_err(),
            "it is not a file"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refusal_is_told_apart_by_what_can_be_done_about_it() {
    let asleep = Fault::new(ErrorCode::Conflict, "the containers VM is asleep: wake it");
    let old = Fault::new(
        ErrorCode::Invalid,
        "a frame that does not parse: unknown variant `container.files`",
    );
    let other = Fault::new(ErrorCode::NotFound, "no such file or directory");
    assert_eq!(refusal(&asleep), Refusal::Asleep);
    assert_eq!(refusal(&old), Refusal::TooOld);
    assert_eq!(
        refusal(&other),
        Refusal::Said("no such file or directory".into())
    );
}
