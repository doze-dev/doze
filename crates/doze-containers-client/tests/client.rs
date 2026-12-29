//! The client against a scripted engine: a Unix socket whose other end answers with fixed lines.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;

use doze_containers_client::control::{Answer, Op};
use doze_containers_client::{Client, ConnectError, ErrorCode};

fn socket(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dzcl-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("engine.sock")
}

/// An engine that reads the client's hello, answers with `hello`, then for each request line answers with the
/// lines `answers` gives for it. Returns the lines it read.
fn engine(
    path: &PathBuf,
    hello: &'static str,
    answers: fn(&str) -> Vec<String>,
) -> std::thread::JoinHandle<Vec<String>> {
    let listener = UnixListener::bind(path).unwrap();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut out = stream;
        let mut seen = Vec::new();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        seen.push(line.trim_end().to_owned());
        out.write_all(hello.as_bytes()).unwrap();
        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return seen;
            }
            seen.push(line.trim_end().to_owned());
            for answer in answers(line.trim_end()) {
                out.write_all(answer.as_bytes()).unwrap();
            }
        }
    })
}

/// What answers and never ends its line is not held whole: not in the hello, not in an answer, not where a stream opens.
#[test]
fn a_line_without_an_end_is_refused() {
    let hello: &[u8] = b"{\"hello\":{\"proto\":1,\"version\":\"0.9.1\"}}\n";
    // Before the flood: nothing, and the hello.
    let path = socket("endless");
    let listener = UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || {
        for first in [&b""[..], hello] {
            let (mut c, _) = listener.accept().unwrap();
            std::thread::spawn(move || {
                let _ = c.write_all(first);
                // More than is taken; a reader that holds it all sees the end and says something else.
                for _ in 0..80 * 16 {
                    if c.write_all(&[b'x'; 64 << 10]).is_err() {
                        return;
                    }
                }
            });
        }
    });
    let connect = || Client::connect_as(&path, "test", "0");
    let err = connect().unwrap_err().to_string();
    assert!(err.contains("a line longer than 1 MB"), "{err}");
    let mut client = connect().unwrap();
    let fault = client.call(Op::VolumeList).unwrap_err();
    let too_long = "a line longer than 64 MB";
    assert!(fault.message.contains(too_long), "{fault:?}");
    assert!(client.is_lost());
}

/// A list of many containers, or of a few with very long variables.
#[test]
fn an_answer_of_five_megabytes_arrives_whole() {
    let path = socket("long");
    let hello = "{\"hello\":{\"proto\":1,\"version\":\"0.9.1\"}}\n";
    let engine = engine(&path, hello, |_| {
        let name = "v".repeat(5 << 20);
        let volume =
            serde_json::json!({"name": name, "bytes": 1, "used_by": [], "anonymous": false});
        let said = serde_json::json!({"id": 1, "ok": {"volumes": [volume]}});
        vec![format!("{said}\n")]
    });
    let mut client = Client::connect_as(&path, "test", "0").unwrap();
    let Answer::Volumes(got) = client.call(Op::VolumeList).unwrap() else {
        panic!("no volumes");
    };
    assert_eq!(got[0].name.len(), 5 << 20);
    drop(client);
    engine.join().unwrap();
}

#[test]
fn nothing_listening_is_no_engine() {
    let path = socket("none");
    match Client::connect(&path) {
        Err(ConnectError::NoEngine { socket, .. }) => assert_eq!(socket, path),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_hello_names_the_client_and_learns_the_engines_version() {
    let path = socket("hello");
    let server = engine(
        &path,
        "{\"hello\":{\"proto\":1,\"version\":\"0.9.1\"}}\n",
        |_| vec!["{\"id\":1,\"ok\":{\"done\":{}}}\n".to_owned()],
    );
    let mut client = Client::connect_as(&path, "cli", "1.2.3").unwrap();
    assert_eq!(client.engine_version(), "0.9.1");
    assert_eq!(
        client.call(Op::ImageRemove { image: "x".into() }).unwrap(),
        Answer::Done {}
    );
    drop(client);
    let seen = server.join().unwrap();
    assert_eq!(
        seen[0],
        r#"{"hello":{"proto":1,"client":"cli","version":"1.2.3"}}"#
    );
    assert_eq!(seen[1], r#"{"id":1,"op":"image.remove","image":"x"}"#);
}

#[test]
fn an_engine_of_another_protocol_is_named_with_both_numbers() {
    let path = socket("newer");
    let _server = engine(
        &path,
        "{\"hello\":{\"proto\":2,\"version\":\"2.0.0\"}}\n",
        |_| Vec::new(),
    );
    match Client::connect(&path) {
        Err(ConnectError::Protocol {
            message,
            engine_proto,
            engine_version,
        }) => {
            assert_eq!(engine_proto, Some(2));
            assert_eq!(engine_version.as_deref(), Some("2.0.0"));
            assert!(
                message.contains("control protocol 2 and this client 1"),
                "{message}"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_engine_that_refuses_the_hello_is_a_protocol_error_with_its_words() {
    let path = socket("refused");
    let _server = engine(
        &path,
        "{\"id\":0,\"err\":{\"code\":\"protocol\",\"message\":\"this engine speaks control protocol 3, not 1\"}}\n",
        |_| Vec::new(),
    );
    match Client::connect(&path) {
        Err(ConnectError::Protocol {
            message,
            engine_proto: None,
            ..
        }) => assert!(
            message.contains("speaks control protocol 3, not 1"),
            "{message}"
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn stats_gives_each_sample_and_a_fault_ends_a_call() {
    let path = socket("stats");
    let server = engine(&path, "{\"hello\":{\"proto\":1}}\n", |request| {
        if request.contains("\"op\":\"stats\"") {
            vec![
                    "{\"id\":1,\"ok\":{\"done\":{}}}\n".to_owned(),
                    "{\"id\":1,\"event\":{\"seq\":1,\"at_ms\":5,\"event\":\"stats\",\"containers\":[{\"id\":\"a\",\"memory_bytes\":9,\"cpu_usec\":1,\"pids\":1}]}}\n".to_owned(),
                    "{\"id\":1,\"event\":{\"seq\":2,\"at_ms\":6,\"event\":\"stats\",\"containers\":[]}}\n".to_owned(),
                ]
        } else if request.contains("cancel") {
            Vec::new()
        } else {
            vec!["{\"id\":3,\"err\":{\"code\":\"conflict\",\"message\":\"1 container is running (web)\"}}\n".to_owned()]
        }
    });
    let mut client = Client::connect(&path).unwrap();
    let mut got = Vec::new();
    client
        .stats(None, |at_ms, view| {
            got.push((at_ms, view.containers.len()));
            got.len() < 2
        })
        .unwrap();
    assert_eq!(got, vec![(5, 1), (6, 0)]);
    let refused = client
        .call(Op::EngineStop {
            force: false,
            exit: true,
        })
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    drop(client);
    let seen = server.join().unwrap();
    assert_eq!(seen[2], r#"{"id":2,"op":"cancel","target":1}"#);
    assert_eq!(seen[3], r#"{"id":3,"op":"engine.stop","exit":true}"#);
}

#[test]
fn files_are_listed_and_read_and_an_older_engine_and_a_sleeping_vm_are_told_apart() {
    let path = socket("files");
    let server = engine(
        &path,
        "{\"hello\":{\"proto\":1,\"version\":\"0.9.1\"}}\n",
        |line| {
            let id = if line.contains("\"id\":1,") {
                1
            } else if line.contains("\"id\":2,") {
                2
            } else if line.contains("\"id\":3,") {
                3
            } else {
                4
            };
            vec![match id {
                1 => "{\"id\":1,\"ok\":{\"files\":{\"path\":\"/\",\"entries\":[{\"name\":\"etc\",\"kind\":\"dir\",\"size\":0,\"mode\":16877,\"mtime_secs\":0}],\"total\":1}}}\n".to_owned(),
                2 => "{\"id\":2,\"ok\":{\"chunk\":{\"path\":\"/etc/hosts\",\"size\":2,\"mtime_secs\":0,\"offset\":0,\"bytes\":\"aGk=\"}}}\n".to_owned(),
                3 => "{\"id\":3,\"err\":{\"code\":\"conflict\",\"message\":\"the containers VM is asleep: wake it to browse the files of web\"}}\n".to_owned(),
                _ => "{\"id\":4,\"err\":{\"code\":\"invalid\",\"message\":\"a frame that does not parse: unknown variant `container.files`, expected one of `cancel`\"}}\n".to_owned(),
            }]
        },
    );
    let mut client = Client::connect(&path).unwrap();
    let listing = client.files("web", "/", false).unwrap();
    assert_eq!(listing.entries[0].name, "etc");
    let chunk = client.read("web", "/etc/hosts", (0, 1024), false).unwrap();
    assert_eq!(chunk.bytes, b"hi");
    let asleep = client.files("web", "/", false).unwrap_err();
    assert!(doze_containers_client::files::asleep(&asleep));
    assert!(!doze_containers_client::files::unknown_op(&asleep));
    let old = client.files("web", "/", true).unwrap_err();
    assert!(doze_containers_client::files::unknown_op(&old));
    assert!(!doze_containers_client::files::asleep(&old));
    drop(client);
    let seen = server.join().unwrap();
    assert_eq!(
        seen[1],
        r#"{"id":1,"op":"container.files","container":"web","path":"/"}"#
    );
    assert_eq!(
        seen[2],
        r#"{"id":2,"op":"container.read","container":"web","path":"/etc/hosts","length":1024}"#
    );
    assert_eq!(
        seen[4],
        r#"{"id":4,"op":"container.files","container":"web","path":"/","wake":true}"#
    );
}

/// An engine that takes the connection, or a request, and never says a word fails the call in the time given; without
/// a limit it is waited for.
#[test]
fn an_engine_that_says_nothing_fails_the_call_in_time() {
    let path = socket("silent");
    let listener = UnixListener::bind(&path).unwrap();
    let limit = std::time::Duration::from_millis(150);
    let from = std::time::Instant::now();
    let err = Client::connect_within(&path, "test", "0", limit).unwrap_err();
    assert!(
        err.to_string().contains("it said nothing for 150ms"),
        "{err}"
    );
    drop(listener.accept().unwrap());
    let greets = std::thread::spawn(move || {
        let (mut c, _) = listener.accept().unwrap();
        c.write_all(b"{\"hello\":{\"proto\":1,\"version\":\"0.9.1\"}}\n")
            .unwrap();
        c
    });
    let mut client = Client::connect_within(&path, "test", "0", limit).unwrap();
    let _open = greets.join().unwrap();
    let fault = client.call(Op::VolumeList).unwrap_err();
    assert!(fault.message.contains("it said nothing"), "{fault:?}");
    assert!(client.is_lost(), "what it asked for may be done yet");
    assert!(from.elapsed().as_secs() < 5, "{:?}", from.elapsed());
}

/// One that is given a minute for a request is not given that for its hello, which takes no work.
#[test]
fn a_long_limit_is_not_the_hellos() {
    let path = socket("long");
    let _listener = UnixListener::bind(&path).unwrap();
    let from = std::time::Instant::now();
    let limit = std::time::Duration::from_secs(60);
    // One whose lock is held runs.
    let lock = std::fs::File::create(path.with_file_name("daemon.lock")).unwrap();
    lock.lock().unwrap();
    let err = Client::connect_within(&path, "test", "0", limit).unwrap_err();
    assert!(err.to_string().contains("it said nothing for 10s"), "{err}");
    assert!(from.elapsed().as_secs() < 20, "{:?}", from.elapsed());
}

/// The limit is for the hello alone. A database that takes longer than that to stop is waited for.
#[test]
fn a_limit_on_the_hello_does_not_reach_what_is_asked_after_it() {
    let path = socket("greeted");
    let listener = UnixListener::bind(&path).unwrap();
    let limit = std::time::Duration::from_millis(150);
    let err = Client::greeted_within(&path, "test", "0", limit).unwrap_err();
    assert!(err.to_string().contains("it said nothing"), "{err}");
    drop(listener.accept().unwrap());
    let engine = std::thread::spawn(move || {
        let (mut c, _) = listener.accept().unwrap();
        c.write_all(b"{\"hello\":{\"proto\":1,\"version\":\"0.9.1\"}}\n")
            .unwrap();
        std::thread::sleep(limit * 4);
        c.write_all(b"{\"id\":1,\"ok\":{\"volumes\":[]}}\n")
            .unwrap();
        c
    });
    let mut client = Client::greeted_within(&path, "test", "0", limit).unwrap();
    client.call(Op::VolumeList).unwrap();
    let _open = engine.join().unwrap();
}

/// Who says no limit waits a few seconds for the hello of an engine that runs, and is told which process it is.
#[test]
fn an_engine_that_hangs_is_named_by_its_process() {
    let path = socket("hangs");
    let _listener = UnixListener::bind(&path).unwrap();
    let lock = std::fs::File::create(path.with_file_name("daemon.lock")).unwrap();
    lock.lock().unwrap();
    let from = std::time::Instant::now();
    let err = Client::connect(&path).unwrap_err();
    assert!(from.elapsed().as_secs() < 9, "{:?}", from.elapsed());
    let ConnectError::Silent(silent) = &err else {
        panic!("{err:?}");
    };
    assert_eq!(silent.pid, Some(std::process::id()), "it has the lock");
    assert!(err.to_string().contains("but does not answer"), "{err}");
}

/// An engine that greets everybody and then says nothing: what it only has to look up is not waited for longer than ten
/// seconds, by who set no limit at all.
#[test]
fn a_look_that_is_never_answered_ends() {
    let path = socket("deaf");
    let _server = engine(&path, "{\"hello\":{\"proto\":1}}\n", |_| Vec::new());
    let mut client = Client::connect(&path).unwrap();
    let from = std::time::Instant::now();
    let fault = client.call(Op::EngineStatus).unwrap_err();
    assert!(fault.message.contains("does not answer"), "{fault:?}");
    assert!(fault.hint.is_some() && client.is_lost());
    assert!((9..15).contains(&from.elapsed().as_secs()));
}
