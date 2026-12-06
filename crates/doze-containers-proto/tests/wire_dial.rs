//! The guest protocol's dial requests and the dial port's sessions, as they read on the wire.
#![allow(clippy::unwrap_used, clippy::too_many_lines)] // WHY: a test of fixed lines

use doze_containers_proto::StreamTicket;
use doze_containers_proto::guest::{Answer, Frame, Op, Request, UplinkInfo};
use doze_containers_proto::wire::{decode, encode};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}
#[test]
fn a_dial_names_a_port_and_a_ticket_and_the_uplink_says_what_dhcp_gave() {
    let dial = Request {
        id: 27,
        op: Op::Dial {
            container: "web".into(),
            port: 80,
            address: None,
            stdio: StreamTicket("d1".into()),
            protocol: None,
            wait_ms: 0,
        },
    };
    assert_eq!(
        line(&dial),
        r#"{"id":27,"op":"dial","container":"web","port":80,"stdio":"d1"}"#
    );
    let to: Request = decode(
        br#"{"id":27,"op":"dial","container":"web","port":80,"address":"172.18.0.2","stdio":"d1"}"#,
    )
    .unwrap();
    assert!(
        matches!(to.op, Op::Dial { address: Some(a), protocol: None, .. } if a.to_string() == "172.18.0.2")
    );
    // UDP is the same request with one more field; a line without it means TCP, as it always did.
    let udp = Request {
        id: 29,
        op: Op::Dial {
            container: "dns".into(),
            port: 53,
            address: None,
            stdio: StreamTicket("u1".into()),
            protocol: Some("udp".into()),
            wait_ms: 0,
        },
    };
    let golden =
        r#"{"id":29,"op":"dial","container":"dns","port":53,"stdio":"u1","protocol":"udp"}"#;
    assert_eq!(line(&udp), golden);
    assert_eq!(decode::<Request>(golden.as_bytes()).unwrap(), udp);
    assert_eq!(
        line(&Request {
            id: 28,
            op: Op::Uplink
        }),
        r#"{"id":28,"op":"uplink"}"#
    );
    let info = UplinkInfo {
        interface: "eth0".into(),
        address: "192.168.64.3/24".parse().ok(),
        router: "192.168.64.1".parse().ok(),
        resolvers: vec!["192.168.64.1".parse().unwrap()],
        took_ms: Some(131),
        failed: None,
    };
    let up = Frame::Ok {
        id: 28,
        answer: Answer::Uplink(info),
    };
    assert_eq!(
        line(&up),
        r#"{"ok":{"id":28,"answer":{"uplink":{"interface":"eth0","address":"192.168.64.3/24","router":"192.168.64.1","resolvers":["192.168.64.1"],"took_ms":131}}}}"#
    );
    // Before the lease: the interface and nothing else.
    let waiting = Frame::Ok {
        id: 28,
        answer: Answer::Uplink(UplinkInfo {
            interface: "eth0".into(),
            ..UplinkInfo::default()
        }),
    };
    assert_eq!(
        line(&waiting),
        r#"{"ok":{"id":28,"answer":{"uplink":{"interface":"eth0","resolvers":[]}}}}"#
    );
}

#[test]
fn a_dial_may_wait_for_its_port_to_listen() {
    let waiting = Request {
        id: 30,
        op: Op::Dial {
            container: "web".into(),
            port: 80,
            address: None,
            stdio: StreamTicket("d2".into()),
            protocol: None,
            wait_ms: 2000,
        },
    };
    assert_eq!(
        line(&waiting),
        r#"{"id":30,"op":"dial","container":"web","port":80,"stdio":"d2","wait_ms":2000}"#
    );
    assert_eq!(
        decode::<Request>(line(&waiting).as_bytes()).unwrap(),
        waiting
    );
    // Without it, a dial reads and writes as it always did.
    let plain: Request =
        decode(br#"{"id":27,"op":"dial","container":"web","port":80,"stdio":"d1"}"#).unwrap();
    assert!(matches!(plain.op, Op::Dial { wait_ms: 0, .. }));
}

#[test]
fn a_dial_port_connection_opens_with_its_published_port() {
    use doze_containers_proto::guest::{DIAL_CONNECTED, PortDial};
    let hello = PortDial {
        container: "8097bb91ce1e".into(),
        port: 80,
        wait_ms: 0,
    };
    assert_eq!(line(&hello), r#"{"container":"8097bb91ce1e","port":80}"#);
    let waking = PortDial {
        wait_ms: 30_000,
        ..hello.clone()
    };
    assert_eq!(
        line(&waking),
        r#"{"container":"8097bb91ce1e","port":80,"wait_ms":30000}"#
    );
    assert_eq!(
        decode::<PortDial>(br#"{"container":"8097bb91ce1e","port":80,"later":true}"#).unwrap(),
        hello
    );
    assert!(decode::<PortDial>(br#"{"container":"8097bb91ce1e"}"#).is_err());
    assert!(decode::<PortDial>(br#"{"container":"x","port":65536}"#).is_err());
    // The agent's answer: one zero byte, or an `err` frame, whose first byte is `{`.
    assert_eq!(DIAL_CONNECTED, 0);
    let refused = Frame::Err {
        id: 0,
        fault: doze_containers_proto::Fault::new(
            doze_containers_proto::ErrorCode::NotFound,
            "port 80 of 8097bb91ce1e is not published",
        ),
    };
    assert_eq!(
        line(&refused),
        r#"{"err":{"id":0,"fault":{"code":"not-found","message":"port 80 of 8097bb91ce1e is not published"}}}"#
    );
}

#[test]
fn a_dial_port_session_is_frames_each_way_and_the_next_follows_the_end() {
    use doze_containers_proto::frames::{Deframer, FrameError, MAX_FRAME, header, push_frame};
    assert_eq!(header(5), [0, 0, 0, 5]);
    assert_eq!(header(0x0102_0304), [1, 2, 3, 4]);
    let mut stream = Vec::new();
    push_frame(&mut stream, b"HTTP/");
    push_frame(&mut stream, b"1.0");
    push_frame(&mut stream, b"");
    assert_eq!(
        stream, b"\0\0\0\x05HTTP/\0\0\0\x031.0\0\0\0\0",
        "the bytes on the wire"
    );
    // The next session's line follows the end frame, and is not the frames'.
    let next = b"{\"container\":\"w\",\"port\":80}\n";
    stream.extend_from_slice(next);
    // Whole, and in pieces of every size: the same payload, the end seen, and the line left over whole.
    for piece in 1..=stream.len() {
        let mut deframer = Deframer::new();
        let mut got = Vec::new();
        let mut left = Vec::new();
        for chunk in stream.chunks(piece) {
            if deframer.ended() {
                left.extend_from_slice(chunk);
                continue;
            }
            let used = deframer
                .feed(chunk, |p| -> Result<(), ()> {
                    got.extend_from_slice(p);
                    Ok(())
                })
                .unwrap()
                .unwrap();
            left.extend_from_slice(&chunk[used..]);
        }
        assert!(deframer.ended(), "pieces of {piece}");
        assert_eq!(got, b"HTTP/1.0");
        assert_eq!(left, next, "pieces of {piece}");
    }
    let mut ignore = |_: &[u8]| -> Result<(), ()> { Ok(()) };
    let too_long = u32::try_from(MAX_FRAME + 1).unwrap();
    assert_eq!(
        Deframer::new().feed(&header(too_long), &mut ignore),
        Err(FrameError::TooLong(too_long))
    );
    let most = u32::try_from(MAX_FRAME).unwrap();
    assert_eq!(Deframer::new().feed(&header(most), &mut ignore), Ok(Ok(4)));
    // The writer's failure is given back, and nothing after it is written.
    let mut calls = 0;
    let failed = Deframer::new().feed(&stream, |_| {
        calls += 1;
        Err("closed")
    });
    assert_eq!((failed, calls), (Ok(Err("closed")), 1));
}

/// A stream session on the dial port: the stream connection's own hello line opens it, and everything after it is
/// frames each way, the agent's hello line first; each way ends with its empty frame, and the next session's line
/// follows. The agent in a VM serves every stream this way (guest protocol 2), with no feature to say so.
#[test]
fn a_stream_session_opens_with_the_stream_hello_and_is_frames_each_way() {
    use doze_containers_proto::frames::push_frame;
    use doze_containers_proto::guest::PortDial;
    use doze_containers_proto::{GUEST_PROTO, Hello};
    assert_eq!(GUEST_PROTO, 2);
    let opening = Hello {
        proto: GUEST_PROTO,
        peer: "engine".into(),
        version: String::new(),
        stream: Some(StreamTicket("x-0123456789abcdef01234567".into())),
    };
    assert_eq!(
        line(&opening),
        format!(
            r#"{{"proto":{GUEST_PROTO},"peer":"engine","stream":"x-0123456789abcdef01234567"}}"#
        )
    );
    // Not a port's line, and a port's line is not a stream's: the agent tells them apart by what decodes.
    assert!(decode::<PortDial>(line(&opening).as_bytes()).is_err());
    let port = r#"{"container":"8097bb91ce1e","port":80}"#;
    assert!(decode::<Hello>(port.as_bytes()).is_err());
    // The engine's side: the client's input, then its end.
    let mut up = Vec::new();
    push_frame(&mut up, b"in\n");
    push_frame(&mut up, b"");
    assert_eq!(up, b"\0\0\0\x03in\n\0\0\0\0");
    // The agent's side: its hello line in the frames, then the process's output (Docker's own 8-byte frames
    // inside ours), then the end.
    let mut down = Vec::new();
    push_frame(&mut down, br#"{"proto":2,"peer":"agent"}"#);
    push_frame(&mut down, b"\n");
    push_frame(&mut down, b"\x01\0\0\0\0\0\0\x03in\n");
    push_frame(&mut down, b"");
    assert_eq!(
        down,
        b"\0\0\0\x1a{\"proto\":2,\"peer\":\"agent\"}\0\0\0\x01\n\0\0\0\x0b\x01\0\0\0\0\0\0\x03in\n\0\0\0\0"
    );
    // A refusal: one `err` line in the frames, then the end.
    let refused = Frame::Err {
        id: 0,
        fault: doze_containers_proto::Fault::new(
            doze_containers_proto::ErrorCode::NotFound,
            "no process has that stream, or its output has been delivered",
        ),
    };
    assert_eq!(
        line(&refused),
        r#"{"err":{"id":0,"fault":{"code":"not-found","message":"no process has that stream, or its output has been delivered"}}}"#
    );
}
