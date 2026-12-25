//! The contracts as bytes. These lines are the protocol: a change that breaks one is a new protocol number.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_containers_proto::control::{
    Answer, Create, EventKind, Frame, FrameBody, Greeting, Op, Request, Sleep,
};
use doze_containers_proto::wire::{Decoder, MAX_LINE, decode, encode};
use doze_containers_proto::{ErrorCode, Fault, Hello, StreamTicket, guest};
use proptest::prelude::*;

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
fn the_control_protocol_reads_as_documented() {
    let hello = Greeting::client("cli", "");
    assert_eq!(line(&hello), r#"{"hello":{"proto":1,"client":"cli"}}"#);
    // The guest protocol keeps its bare hello.
    let guest = Hello {
        proto: 2,
        peer: "engine".into(),
        version: String::new(),
        stream: None,
    };
    assert_eq!(line(&guest), r#"{"proto":2,"peer":"engine"}"#);
    let start = Request {
        id: 7,
        op: Op::ContainerStart {
            container: "web".into(),
        },
    };
    assert_eq!(
        line(&start),
        r#"{"id":7,"op":"container.start","container":"web"}"#
    );
    assert_eq!(
        line(&Request {
            id: 8,
            op: Op::EngineStatus
        }),
        r#"{"id":8,"op":"engine.status"}"#
    );
    assert_eq!(
        line(&Request {
            id: 9,
            op: Op::Cancel { target: 3 }
        }),
        r#"{"id":9,"op":"cancel","target":3}"#
    );
    let done = Frame {
        id: 7,
        body: FrameBody::Ok(Answer::Done {}),
    };
    assert_eq!(line(&done), r#"{"id":7,"ok":{"done":{}}}"#);
    let ticket = Frame {
        id: 2,
        body: FrameBody::Ok(Answer::Stream(StreamTicket("t-1".into()))),
    };
    assert_eq!(line(&ticket), r#"{"id":2,"ok":{"stream":"t-1"}}"#);
    let refused = Frame {
        id: 7,
        body: FrameBody::Err(Fault::new(ErrorCode::WakeFailed, "the VM did not start")),
    };
    assert_eq!(
        line(&refused),
        r#"{"id":7,"err":{"code":"wake-failed","message":"the VM did not start"}}"#
    );
    assert_eq!(
        line(&Frame {
            id: 4,
            body: FrameBody::End {}
        }),
        r#"{"id":4,"end":{}}"#
    );
}

#[test]
fn a_create_carries_the_run_request_and_reads_back() {
    let text = r#"{"id":1,"op":"container.create","name":"db","image":"postgres:16","request":{"env":["POSTGRES_PASSWORD=x"],"user":"postgres"},"sleep":{"rule":"after","idle_secs":300}}"#;
    let request: Request = decode(text.as_bytes()).unwrap();
    let Op::ContainerCreate(create) = &request.op else {
        panic!("{request:?}")
    };
    assert_eq!(create.name.as_deref(), Some("db"));
    assert_eq!(create.request.user.as_deref(), Some("postgres"));
    assert_eq!(create.sleep, Sleep::After(300));
    let again: Request = decode(&encode(&request).unwrap()).unwrap();
    assert_eq!(again, request);
    let minimal: Request = decode(br#"{"id":2,"op":"container.create","image":"alpine"}"#).unwrap();
    let Op::ContainerCreate(create) = minimal.op else {
        panic!()
    };
    assert_eq!(
        *create,
        Create {
            name: None,
            image: "alpine".into(),
            request: Default::default(),
            sleep: Sleep::Default,
            stack: None,
            auto_remove: false,
        }
    );
}

#[test]
fn what_a_newer_peer_adds_is_ignored_and_what_is_unknown_is_refused() {
    let newer = br#"{"id":5,"op":"container.stop","container":"web","grace_secs":3,"added_in_proto_2":true}"#;
    let request: Request = decode(newer).unwrap();
    assert_eq!(
        request.op,
        Op::ContainerStop {
            container: "web".into(),
            grace_secs: Some(3)
        }
    );
    let unknown: Result<Request, Fault> = decode(br#"{"id":5,"op":"container.teleport"}"#);
    assert_eq!(unknown.unwrap_err().code, ErrorCode::Invalid);
}

#[test]
fn container_sleep_reads_as_documented() {
    let sleep = Request {
        id: 6,
        op: Op::ContainerSleep {
            container: "post-mail".into(),
            if_unused: false,
        },
    };
    let text = r#"{"id":6,"op":"container.sleep","container":"post-mail"}"#;
    assert_eq!(line(&sleep), text);
    assert_eq!(decode::<Request>(text.as_bytes()).unwrap(), sleep);
    // Only if nothing uses it: the word is there only when it was asked so, and the refusal has a code of its own.
    let idle = Request {
        id: 7,
        op: Op::ContainerSleep {
            container: "post-mail".into(),
            if_unused: true,
        },
    };
    let text = r#"{"id":7,"op":"container.sleep","container":"post-mail","if_unused":true}"#;
    assert_eq!(line(&idle), text);
    assert_eq!(decode::<Request>(text.as_bytes()).unwrap(), idle);
    assert_eq!(line(&ErrorCode::InUse), r#""in-use""#);
}

#[test]
fn an_ended_command_says_whose_it_was_when_it_was_a_use() {
    let event = |container: Option<&str>| EventKind::ExecExited {
        stream: StreamTicket("x-1".into()),
        exit_code: 0,
        container: container.map(str::to_owned),
    };
    for (event, text) in [
        (
            event(None),
            r#"{"event":"exec-exited","stream":"x-1","exit_code":0}"#,
        ),
        (
            event(Some("c1")),
            r#"{"event":"exec-exited","stream":"x-1","exit_code":0,"container":"c1"}"#,
        ),
    ] {
        assert_eq!(line(&event), text);
        assert_eq!(decode::<EventKind>(text.as_bytes()).unwrap(), event);
    }
}

#[test]
fn the_guest_protocol_reads_as_documented() {
    let freeze = guest::Request {
        id: 3,
        op: guest::Op::Freeze {
            container: "c1".into(),
        },
    };
    assert_eq!(line(&freeze), r#"{"id":3,"op":"freeze","container":"c1"}"#);
    let clock = guest::Request {
        id: 4,
        op: guest::Op::SetClock {
            unix_nanos: 1_800_000_000_000_000_000,
        },
    };
    assert_eq!(
        line(&clock),
        r#"{"id":4,"op":"set-clock","unix_nanos":1800000000000000000}"#
    );
    let started = guest::Frame::Ok {
        id: 3,
        answer: guest::Answer::Started { pid: 42 },
    };
    assert_eq!(
        line(&started),
        r#"{"ok":{"id":3,"answer":{"started":{"pid":42}}}}"#
    );
    let exited = guest::Frame::Event(guest::Event::Exited {
        container: "c1".into(),
        stdio: StreamTicket("s".into()),
        exit_code: 137,
        oom: true,
        dropped_bytes: 0,
    });
    assert_eq!(
        line(&exited),
        r#"{"event":{"event":"exited","container":"c1","stdio":"s","exit_code":137,"oom":true}}"#
    );
    let prepare: guest::Request =
        decode(br#"{"id":1,"op":"prepare","container":"c1","layers":[{"kind":"device","device":"/dev/vdb"},{"kind":"file","path":"/l/1.erofs"}]}"#).unwrap();
    let guest::Op::Prepare {
        layers, read_only, ..
    } = prepare.op
    else {
        panic!()
    };
    assert_eq!((layers.len(), read_only), (2, false));
}

#[test]
fn start_carries_the_whole_plan_and_a_line_without_one_still_parses() {
    let image = doze_oci::ImageConfig::parse(br#"{"config":{"Cmd":["/bin/true"]}}"#).unwrap();
    let host = doze_runspec::Host {
        container_id: "c1".into(),
        ..Default::default()
    };
    let plan = doze_runspec::RunPlan::new(
        &image,
        &doze_runspec::ContainerRequest::default(),
        &host,
        doze_runspec::Facts::default(),
    )
    .unwrap();
    let start = guest::Request {
        id: 5,
        op: guest::Op::Start {
            container: "c1".into(),
            plan: Some(Box::new(plan.clone())),
            stop_signal: 15,
            stop_secs: 10,
            stdio: StreamTicket("s".into()),
        },
    };
    let text = line(&start);
    assert!(
        text.starts_with(
            r#"{"id":5,"op":"start","container":"c1","plan":{"process":{"argv":["/bin/true"],"#
        ),
        "{text}"
    );
    assert!(text.ends_with(r#""stdio":"s"}"#), "{text}");
    for part in [
        r#""capabilities":[0,1,4,3,27,13,6,7,31,8,10,18,5,29]"#,
        r#""devices":[{"kind":"Char","major":null,"minor":null,"read":false,"write":false,"mknod":true},"#,
        r#""cgroup":{"files":[],"warnings":[]}"#,
        r#""files":{"hosts":"127.0.0.1\tlocalhost\n","hostname":"c1\n","#,
    ] {
        assert!(text.contains(part), "{part}");
    }
    assert_eq!(decode::<guest::Request>(text.as_bytes()).unwrap(), start);
    // The form before the plan: it parses, with no plan, and the agent refuses it under its id.
    let old: guest::Request =
        decode(br#"{"id":6,"op":"exec","container":"c1","spec":{"argv":["ps"]},"stdio":"t"}"#)
            .unwrap();
    assert_eq!(
        old.op,
        guest::Op::Exec {
            container: "c1".into(),
            plan: None,
            stdio: StreamTicket("t".into())
        }
    );
    assert_eq!(
        line(&old),
        r#"{"id":6,"op":"exec","container":"c1","stdio":"t"}"#
    );
}

#[test]
fn a_fault_can_carry_an_exit_code_and_an_agent_can_say_not_ready() {
    let plain = Fault::new(ErrorCode::NotFound, "No such container: x");
    assert_eq!(
        line(&plain),
        r#"{"code":"not-found","message":"No such container: x"}"#
    );
    let failed = guest::Frame::Err {
        id: 7,
        fault: Fault::new(
            ErrorCode::NotFound,
            "exec: \"nosuch\": executable file not found in $PATH",
        )
        .with_exit_code(127),
    };
    assert_eq!(
        line(&failed),
        r#"{"err":{"id":7,"fault":{"code":"not-found","message":"exec: \"nosuch\": executable file not found in $PATH","exit_code":127}}}"#
    );
    assert_eq!(
        decode::<Fault>(br#"{"code":"host","message":"m"}"#)
            .unwrap()
            .exit_code,
        None
    );
    let not_ready = guest::Frame::NotReady {
        missing: vec!["erofs".into(), "cgroup.memory".into()],
        fault: Fault::new(
            ErrorCode::Host,
            "the kernel 5.4 cannot run containers: it lacks erofs, cgroup.memory",
        ),
    };
    assert_eq!(
        line(&not_ready),
        r#"{"not-ready":{"missing":["erofs","cgroup.memory"],"fault":{"code":"host","message":"the kernel 5.4 cannot run containers: it lacks erofs, cgroup.memory"}}}"#
    );
    assert_eq!(
        decode::<guest::Frame>(line(&not_ready).as_bytes()).unwrap(),
        not_ready
    );
}

#[test]
fn error_codes_are_spelled_as_the_contract_says() {
    let codes = [
        (ErrorCode::Protocol, "protocol"),
        (ErrorCode::Invalid, "invalid"),
        (ErrorCode::NotFound, "not-found"),
        (ErrorCode::Conflict, "conflict"),
        (ErrorCode::Unchanged, "unchanged"),
        (ErrorCode::Unsupported, "unsupported"),
        (ErrorCode::WakeFailed, "wake-failed"),
        (ErrorCode::Host, "host"),
        (ErrorCode::Registry, "registry"),
        (ErrorCode::Cancelled, "cancelled"),
        (ErrorCode::Internal, "internal"),
    ];
    for (code, text) in codes {
        assert_eq!(serde_json::to_string(&code).unwrap(), format!("\"{text}\""));
    }
}

#[test]
fn the_decoder_bounds_a_line_and_recovers() {
    let mut d = Decoder::new();
    let mut seen: Vec<Result<Vec<u8>, ErrorCode>> = Vec::new();
    let mut feed = |d: &mut Decoder, bytes: &[u8]| {
        d.push(bytes, |l| {
            seen.push(l.map(<[u8]>::to_vec).map_err(|f| f.code))
        })
    };
    feed(&mut d, b"{\"a\":1}\r\n{\"b\"");
    feed(&mut d, b":2}\n");
    let big = vec![b'x'; MAX_LINE + 10];
    feed(&mut d, &big);
    assert!(d.pending() == 0, "an over-long line is not held");
    feed(&mut d, &big);
    feed(&mut d, b"tail of the long line\n{\"c\":3}\n");
    assert_eq!(
        seen,
        [
            Ok(b"{\"a\":1}".to_vec()),
            Ok(b"{\"b\":2}".to_vec()),
            Err(ErrorCode::Invalid),
            Ok(b"{\"c\":3}".to_vec())
        ]
    );
}

proptest! {
    #[test]
    fn lines_survive_any_cutting(lines in proptest::collection::vec("[ -~]{0,60}", 0..12), cuts in proptest::collection::vec(1usize..17, 1..40)) {
        let stream: Vec<u8> = lines.iter().flat_map(|l| l.bytes().chain(*b"\n")).collect();
        let mut d = Decoder::new();
        let mut out = Vec::new();
        let (mut at, mut i) = (0, 0);
        while at < stream.len() {
            let n = cuts[i % cuts.len()].min(stream.len() - at);
            d.push(&stream[at..at + n], |l| out.push(String::from_utf8(l.unwrap().to_vec()).unwrap()));
            at += n;
            i += 1;
        }
        prop_assert_eq!(out, lines);
    }

    #[test]
    fn any_bytes_as_a_frame_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        let _ = decode::<Request>(&bytes);
        let _ = decode::<Frame>(&bytes);
        let _ = decode::<guest::Request>(&bytes);
        let _ = decode::<guest::Frame>(&bytes);
        let _ = decode::<Hello>(&bytes);
    }
}

#[test]
fn an_engine_that_was_away_can_ask_what_is_there() {
    let list = guest::Request {
        id: 8,
        op: guest::Op::List,
    };
    assert_eq!(line(&list), r#"{"id":8,"op":"list"}"#);
    let listed = guest::Frame::Ok {
        id: 8,
        answer: guest::Answer::Listed(vec![
            guest::Listing {
                container: "web".into(),
                state: guest::ContainerState::Running,
                exited: None,
                processes: vec![guest::ProcessListing {
                    stdio: StreamTicket("s1".into()),
                    pid: 41,
                    first: true,
                    buffered_bytes: 512,
                    dropped_bytes: 0,
                }],
            },
            guest::Listing {
                container: "job".into(),
                state: guest::ContainerState::Exited,
                exited: Some((137, true)),
                processes: Vec::new(),
            },
        ]),
    };
    assert_eq!(
        line(&listed),
        r#"{"ok":{"id":8,"answer":{"listed":[{"container":"web","state":"running","processes":[{"stdio":"s1","pid":41,"first":true,"buffered_bytes":512,"dropped_bytes":0}]},{"container":"job","state":"exited","exited":[137,true],"processes":[]}]}}}"#
    );
    assert_eq!(
        decode::<guest::Frame>(line(&listed).as_bytes()).unwrap(),
        listed
    );
    // An exit whose output was partly thrown away says how much; one that lost nothing reads as before.
    let exited = guest::Frame::Event(guest::Event::Exited {
        container: "c1".into(),
        stdio: StreamTicket("s".into()),
        exit_code: 0,
        oom: false,
        dropped_bytes: 4096,
    });
    assert_eq!(
        line(&exited),
        r#"{"event":{"event":"exited","container":"c1","stdio":"s","exit_code":0,"oom":false,"dropped_bytes":4096}}"#
    );
}
