//! A container's files as a person browses them (`container.files`, `container.read`; the guest's `list-dir` and
//! `read-file`), as they read on the wire.
#![allow(clippy::unwrap_used)] // WHY: a test of fixed lines

use doze_containers_proto::control::{self, Answer as ControlAnswer, Frame, FrameBody};
use doze_containers_proto::files::{
    DirEntry, DirListing, EntryKind, FileChunk, LIST_MOST, ListDir, READ_MOST, ReadFile,
    sort_entries,
};
use doze_containers_proto::guest;
use doze_containers_proto::wire::{decode, encode};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

fn entry(name: &str, kind: EntryKind) -> DirEntry {
    DirEntry {
        name: name.into(),
        kind,
        size: 4,
        mode: 0o100_644,
        mtime_secs: 1_765_000_000,
        link: None,
        leads_to: None,
    }
}

#[test]
fn the_control_requests_read_as_written_and_omit_their_defaults() {
    let list = control::Op::ContainerFiles {
        container: "web".into(),
        path: "/etc".into(),
        most: None,
        wake: false,
    };
    let text = r#"{"id":3,"op":"container.files","container":"web","path":"/etc"}"#;
    assert_eq!(
        line(&control::Request {
            id: 3,
            op: list.clone()
        }),
        text
    );
    assert_eq!(
        decode::<control::Request>(text.as_bytes()).unwrap().op,
        list
    );
    let read = control::Op::ContainerRead {
        container: "web".into(),
        path: "/etc/hosts".into(),
        offset: 0,
        length: 262_144,
        wake: true,
    };
    let text = r#"{"id":4,"op":"container.read","container":"web","path":"/etc/hosts","length":262144,"wake":true}"#;
    assert_eq!(
        line(&control::Request {
            id: 4,
            op: read.clone()
        }),
        text
    );
    assert_eq!(
        decode::<control::Request>(text.as_bytes()).unwrap().op,
        read
    );
}

#[test]
fn a_listing_carries_kinds_links_and_its_total() {
    let mut link = entry("lib", EntryKind::Link);
    link.link = Some("usr/lib".into());
    link.leads_to = Some(EntryKind::Dir);
    link.size = 7;
    link.mode = 0o120_777;
    let listing = DirListing {
        path: "/".into(),
        entries: vec![link, entry("hosts", EntryKind::File)],
        total: 3,
    };
    assert!(listing.more());
    let frame = Frame {
        id: 3,
        body: FrameBody::Ok(ControlAnswer::Files(listing)),
    };
    let text = r#"{"id":3,"ok":{"files":{"path":"/","entries":[{"name":"lib","kind":"link","size":7,"mode":41471,"mtime_secs":1765000000,"link":"usr/lib","leads_to":"dir"},{"name":"hosts","kind":"file","size":4,"mode":33188,"mtime_secs":1765000000}],"total":3}}}"#;
    assert_eq!(line(&frame), text);
    assert_eq!(decode::<Frame>(text.as_bytes()).unwrap(), frame);
}

#[test]
fn a_chunk_carries_its_bytes_as_base64_and_says_when_it_reaches_the_end() {
    let chunk = FileChunk {
        path: "/etc/hosts".into(),
        size: 5,
        mtime_secs: 1_765_000_000,
        mtime_nanos: 7,
        offset: 2,
        bytes: vec![0, 0xff, b'\n'],
    };
    assert!(chunk.at_end());
    let text = r#"{"id":4,"ok":{"chunk":{"path":"/etc/hosts","size":5,"mtime_secs":1765000000,"mtime_nanos":7,"offset":2,"bytes":"AP8K"}}}"#;
    let frame = Frame {
        id: 4,
        body: FrameBody::Ok(ControlAnswer::Chunk(chunk.clone())),
    };
    assert_eq!(line(&frame), text);
    assert_eq!(decode::<Frame>(text.as_bytes()).unwrap(), frame);
    let short = FileChunk { size: 6, ..chunk };
    assert!(!short.at_end());
    let bad =
        r#"{"id":4,"ok":{"chunk":{"path":"/x","size":1,"mtime_secs":0,"offset":0,"bytes":"*"}}}"#;
    assert!(decode::<Frame>(bad.as_bytes()).is_err());
}

#[test]
fn the_largest_read_fits_in_one_line() {
    let chunk = FileChunk {
        path: "/".repeat(4096),
        size: u64::MAX,
        mtime_secs: i64::MIN,
        mtime_nanos: u32::MAX,
        offset: u64::MAX,
        bytes: vec![0xff; READ_MOST as usize],
    };
    let frame = Frame {
        id: u64::MAX,
        body: FrameBody::Ok(ControlAnswer::Chunk(chunk)),
    };
    assert!(encode(&frame).is_ok());
}

#[test]
fn the_largest_listing_of_ordinary_names_fits_in_one_line() {
    let mut one = entry(&"n".repeat(64), EntryKind::Link);
    one.link = Some("t".repeat(64));
    one.leads_to = Some(EntryKind::File);
    one.size = u64::MAX;
    let listing = DirListing {
        path: "/".into(),
        entries: vec![one; LIST_MOST as usize],
        total: u32::MAX,
    };
    assert!(
        encode(&guest::Frame::Ok {
            id: 1,
            answer: guest::Answer::Files(listing),
        })
        .is_ok()
    );
}

#[test]
fn the_guest_requests_and_answers_read_as_written() {
    let list = guest::Op::ListDir(ListDir {
        container: "c1".into(),
        path: "/".into(),
        most: Some(10),
    });
    let text = r#"{"id":9,"op":"list-dir","container":"c1","path":"/","most":10}"#;
    assert_eq!(
        line(&guest::Request {
            id: 9,
            op: list.clone()
        }),
        text
    );
    assert_eq!(decode::<guest::Request>(text.as_bytes()).unwrap().op, list);
    let read = guest::Op::ReadFile(ReadFile {
        container: "c1".into(),
        path: "/a".into(),
        offset: 0,
        length: 1,
    });
    let text = r#"{"id":10,"op":"read-file","container":"c1","path":"/a","offset":0,"length":1}"#;
    assert_eq!(
        line(&guest::Request {
            id: 10,
            op: read.clone()
        }),
        text
    );
    assert_eq!(decode::<guest::Request>(text.as_bytes()).unwrap().op, read);
    let answer = guest::Frame::Ok {
        id: 10,
        answer: guest::Answer::Chunk(FileChunk {
            path: "/a".into(),
            size: 1,
            mtime_secs: 0,
            mtime_nanos: 0,
            offset: 0,
            bytes: b"a".to_vec(),
        }),
    };
    let text = r#"{"ok":{"id":10,"answer":{"chunk":{"path":"/a","size":1,"mtime_secs":0,"mtime_nanos":0,"offset":0,"bytes":"YQ=="}}}}"#;
    assert_eq!(line(&answer), text);
    assert_eq!(decode::<guest::Frame>(text.as_bytes()).unwrap(), answer);
}

#[test]
fn an_older_engine_cannot_read_the_new_ops_and_says_which() {
    // What an engine built before these ops says is the decoder's refusal of an unknown variant; the client tells
    // it apart from any other `invalid` by these words.
    #[derive(serde::Deserialize)]
    #[serde(tag = "op")]
    enum Older {
        #[serde(rename = "engine.status")]
        EngineStatus,
    }
    let text = r#"{"op":"container.files","container":"web","path":"/"}"#;
    let refused = serde_json::from_str::<Older>(text)
        .err()
        .unwrap()
        .to_string();
    assert!(refused.contains("unknown variant"), "{refused}");
}

#[test]
fn entries_sort_directories_and_links_to_them_first_then_by_name() {
    let mut to_dir = entry("bin", EntryKind::Link);
    to_dir.leads_to = Some(EntryKind::Dir);
    let mut entries = vec![
        entry("b", EntryKind::File),
        entry("z", EntryKind::Dir),
        to_dir,
        entry("a", EntryKind::Other),
        entry("etc", EntryKind::Dir),
    ];
    sort_entries(&mut entries);
    let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["bin", "etc", "z", "a", "b"]);
}
