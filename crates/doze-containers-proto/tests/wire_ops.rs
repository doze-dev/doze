//! The requests about a running container's processes, limits and files, as they read on the wire.
#![allow(clippy::unwrap_used, clippy::too_many_lines)] // WHY: a test of fixed lines

use doze_containers_proto::StreamTicket;
use doze_containers_proto::guest::{
    Answer, Change, ChangeKind, Frame, Op, PathStat, ProcessInfo, Request,
};
use doze_containers_proto::wire::{decode, encode};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

fn request(id: u64, op: Op) -> String {
    line(&Request { id, op })
}

fn ticket(text: &str) -> StreamTicket {
    StreamTicket(text.to_owned())
}

#[test]
fn top_on_the_wire() {
    assert_eq!(
        request(
            40,
            Op::Top {
                container: "c1".into()
            }
        ),
        r#"{"id":40,"op":"top","container":"c1"}"#
    );
    let first = ProcessInfo {
        pid: 412,
        container_pid: 1,
        ppid: 1,
        uid: 999,
        gid: 999,
        state: "S".into(),
        tty: None,
        cpu_usec: 120_000,
        start_unix_secs: 1_764_374_400,
        command: vec!["postgres".into(), "-c".into(), "max connections=5".into()],
        stdio: Some(ticket("c1.main")),
    };
    let child = ProcessInfo {
        pid: 440,
        container_pid: 27,
        ppid: 412,
        uid: 999,
        gid: 999,
        state: "R".into(),
        tty: Some("pts/0".into()),
        cpu_usec: 0,
        start_unix_secs: 1_764_374_401,
        command: vec!["[postgres]".into()],
        stdio: None,
    };
    let answer = Frame::Ok {
        id: 40,
        answer: Answer::Processes(vec![first, child]),
    };
    let text = r#"{"ok":{"id":40,"answer":{"processes":[{"pid":412,"container_pid":1,"ppid":1,"uid":999,"gid":999,"state":"S","cpu_usec":120000,"start_unix_secs":1764374400,"command":["postgres","-c","max connections=5"],"stdio":"c1.main"},{"pid":440,"container_pid":27,"ppid":412,"uid":999,"gid":999,"state":"R","tty":"pts/0","cpu_usec":0,"start_unix_secs":1764374401,"command":["[postgres]"]}]}}}"#;
    assert_eq!(line(&answer), text);
    assert_eq!(decode::<Frame>(text.as_bytes()).unwrap(), answer);
}

#[test]
fn signal_process_and_update_on_the_wire() {
    let signal = Op::SignalProcess {
        stdio: ticket("c1.exec.7"),
        signal: 9,
    };
    let text = r#"{"id":41,"op":"signal-process","stdio":"c1.exec.7","signal":9}"#;
    assert_eq!(request(41, signal.clone()), text);
    assert_eq!(decode::<Request>(text.as_bytes()).unwrap().op, signal);

    let update = Op::Update {
        container: "c1".into(),
        files: vec![
            ("memory.max".into(), "268435456".into()),
            ("cpu.max".into(), "50000 100000".into()),
        ],
    };
    let text = r#"{"id":42,"op":"update","container":"c1","files":[["memory.max","268435456"],["cpu.max","50000 100000"]]}"#;
    assert_eq!(request(42, update.clone()), text);
    assert_eq!(decode::<Request>(text.as_bytes()).unwrap().op, update);
    let answer = Frame::Ok {
        id: 42,
        answer: Answer::Updated(vec!["memory.max".into(), "cpu.max".into()]),
    };
    let text = r#"{"ok":{"id":42,"answer":{"updated":["memory.max","cpu.max"]}}}"#;
    assert_eq!(line(&answer), text);
    assert_eq!(decode::<Frame>(text.as_bytes()).unwrap(), answer);
}

#[test]
fn archives_on_the_wire() {
    let stat = Op::ArchiveStat {
        container: "c1".into(),
        path: "/etc/os-release".into(),
    };
    let text = r#"{"id":43,"op":"archive-stat","container":"c1","path":"/etc/os-release"}"#;
    assert_eq!(request(43, stat.clone()), text);
    assert_eq!(decode::<Request>(text.as_bytes()).unwrap().op, stat);
    let link = PathStat {
        name: "os-release".into(),
        size: 21,
        mode: 0o120_777,
        mtime_secs: 981_173_106,
        mtime_nanos: 5,
        link_target: "/usr/lib/os-release".into(),
    };
    let answer = Frame::Ok {
        id: 43,
        answer: Answer::Path(link),
    };
    let text = r#"{"ok":{"id":43,"answer":{"path":{"name":"os-release","size":21,"mode":41471,"mtime_secs":981173106,"mtime_nanos":5,"link_target":"/usr/lib/os-release"}}}}"#;
    assert_eq!(line(&answer), text);
    assert_eq!(decode::<Frame>(text.as_bytes()).unwrap(), answer);
    // Left out: no nanoseconds, not a link.
    let plain: Frame = decode(
        br#"{"ok":{"id":43,"answer":{"path":{"name":"f","size":6,"mode":33188,"mtime_secs":1}}}}"#,
    )
    .unwrap();
    let Frame::Ok {
        answer: Answer::Path(plain),
        ..
    } = plain
    else {
        panic!("a path")
    };
    assert_eq!((plain.mtime_nanos, plain.link_target.as_str()), (0, ""));

    let get = Op::ArchiveGet {
        container: "c1".into(),
        path: "/var/log/.".into(),
        stdio: ticket("cp.1"),
    };
    let text =
        r#"{"id":44,"op":"archive-get","container":"c1","path":"/var/log/.","stdio":"cp.1"}"#;
    assert_eq!(request(44, get.clone()), text);
    assert_eq!(decode::<Request>(text.as_bytes()).unwrap().op, get);

    let put = Op::ArchivePut {
        container: "c1".into(),
        path: "/srv".into(),
        stdio: ticket("cp.2"),
        no_overwrite_dir_non_dir: true,
        chown: Some("app:staff".into()),
    };
    let text = r#"{"id":45,"op":"archive-put","container":"c1","path":"/srv","stdio":"cp.2","no_overwrite_dir_non_dir":true,"chown":"app:staff"}"#;
    assert_eq!(request(45, put.clone()), text);
    assert_eq!(decode::<Request>(text.as_bytes()).unwrap().op, put);
    // Left out: directories and files may replace each other, and owners are the archive's.
    let plain = Op::ArchivePut {
        container: "c1".into(),
        path: "/srv".into(),
        stdio: ticket("cp.2"),
        no_overwrite_dir_non_dir: false,
        chown: None,
    };
    let text = r#"{"id":45,"op":"archive-put","container":"c1","path":"/srv","stdio":"cp.2"}"#;
    assert_eq!(request(45, plain.clone()), text);
    assert_eq!(decode::<Request>(text.as_bytes()).unwrap().op, plain);
    // What the engine reads back from the stream of an `archive-put`, after its half-close: one line.
    assert_eq!(
        line(&Frame::Ok {
            id: 0,
            answer: Answer::Done {}
        }),
        r#"{"ok":{"id":0,"answer":{"done":{}}}}"#
    );

    let export = Op::Export {
        container: "c1".into(),
        stdio: ticket("export.1"),
    };
    let text = r#"{"id":46,"op":"export","container":"c1","stdio":"export.1"}"#;
    assert_eq!(request(46, export.clone()), text);
    assert_eq!(decode::<Request>(text.as_bytes()).unwrap().op, export);
}

#[test]
fn changes_on_the_wire() {
    let ask = Op::Changes {
        container: "c1".into(),
        stdio: None,
    };
    let text = r#"{"id":47,"op":"changes","container":"c1"}"#;
    assert_eq!(request(47, ask.clone()), text);
    assert_eq!(decode::<Request>(text.as_bytes()).unwrap().op, ask);
    let streamed = Op::Changes {
        container: "c1".into(),
        stdio: Some(ticket("diff.1")),
    };
    let text = r#"{"id":48,"op":"changes","container":"c1","stdio":"diff.1"}"#;
    assert_eq!(request(48, streamed.clone()), text);
    assert_eq!(decode::<Request>(text.as_bytes()).unwrap().op, streamed);

    let change = |path: &str, kind| Change {
        path: path.into(),
        kind,
    };
    let answer = Frame::Ok {
        id: 47,
        answer: Answer::Changes(vec![
            change("/etc", ChangeKind::Modified),
            change("/etc/motd", ChangeKind::Deleted),
            change("/work", ChangeKind::Added),
        ]),
    };
    let text = r#"{"ok":{"id":47,"answer":{"changes":[{"path":"/etc","kind":"modified"},{"path":"/etc/motd","kind":"deleted"},{"path":"/work","kind":"added"}]}}}"#;
    assert_eq!(line(&answer), text);
    assert_eq!(decode::<Frame>(text.as_bytes()).unwrap(), answer);
    // One line of the stream, when the list is sent on one.
    assert_eq!(
        line(&change("/work", ChangeKind::Added)),
        r#"{"path":"/work","kind":"added"}"#
    );
    // Docker's numbers for the kinds.
    assert_eq!(
        [ChangeKind::Modified, ChangeKind::Added, ChangeKind::Deleted].map(ChangeKind::docker),
        [0, 1, 2]
    );
}

/// The mode of Docker's stat header is Go's `os.FileMode`, whose bits are not Linux's. The numbers are the
/// ones the Docker engine returned for these files (crates/doze-guest/tests/cp-golden/recorded/stat-*.txt).
#[test]
fn a_mode_as_go_numbers_it() {
    let go = |mode: u32| {
        PathStat {
            name: String::new(),
            size: 0,
            mode,
            mtime_secs: 0,
            mtime_nanos: 0,
            link_target: String::new(),
        }
        .go_mode()
    };
    assert_eq!(go(0o100_644), 420);
    assert_eq!(go(0o040_755), 2_147_484_141);
    assert_eq!(go(0o120_777), 134_218_239);
    assert_eq!(go(0o010_600), 33_554_816);
    assert_eq!(go(0o020_644), 69_206_436);
    assert_eq!(go(0o104_755), 8_389_101);
    assert_eq!(go(0o041_777), 2_148_532_735);
    assert_eq!(go(0o042_750), 1 << 31 | 1 << 22 | 0o750);
    assert_eq!(go(0o060_660), 1 << 26 | 0o660);
    assert_eq!(go(0o140_755), 1 << 24 | 0o755);
}
