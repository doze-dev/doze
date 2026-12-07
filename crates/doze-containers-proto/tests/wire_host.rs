//! The guest protocol's requests about the host's files and the engine's socket, as they read on the wire.
#![allow(clippy::unwrap_used)] // WHY: a test of fixed lines

use doze_containers_proto::StreamTicket;
use doze_containers_proto::guest::{
    Answer, EnginePort, Event, Frame, Op, Raised, Request, ShareListing, ShareSpec,
};
use doze_containers_proto::wire::{decode, encode};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

fn share() -> ShareSpec {
    ShareSpec {
        host_path: "/Users/me/app".into(),
        tag: "doze-binds".into(),
        name: Some("s1".into()),
        read_only: true,
    }
}

#[test]
fn shares_on_the_wire() {
    let add = Request {
        id: 40,
        op: Op::ShareAdd(share()),
    };
    assert_eq!(
        line(&add),
        r#"{"id":40,"op":"share-add","host_path":"/Users/me/app","tag":"doze-binds","name":"s1","read_only":true}"#
    );
    assert_eq!(decode::<Request>(line(&add).as_bytes()).unwrap(), add);
    // Left out: a device that shows one directory, shared read-write.
    let whole: Request =
        decode(br#"{"id":41,"op":"share-add","host_path":"/Users/me","tag":"home"}"#).unwrap();
    let Op::ShareAdd(spec) = &whole.op else {
        panic!("{whole:?}")
    };
    assert_eq!((spec.name.as_deref(), spec.read_only), (None, false));
    assert_eq!(
        line(&whole),
        r#"{"id":41,"op":"share-add","host_path":"/Users/me","tag":"home"}"#
    );
    let remove = Request {
        id: 42,
        op: Op::ShareRemove {
            host_path: "/Users/me/app".into(),
        },
    };
    assert_eq!(
        line(&remove),
        r#"{"id":42,"op":"share-remove","host_path":"/Users/me/app"}"#
    );
    assert_eq!(
        line(&Request {
            id: 43,
            op: Op::ShareList
        }),
        r#"{"id":43,"op":"share-list"}"#
    );
    let listed = Frame::Ok {
        id: 43,
        answer: Answer::Shares(vec![ShareListing {
            spec: share(),
            used_by: vec!["web".into()],
        }]),
    };
    assert_eq!(
        line(&listed),
        r#"{"ok":{"id":43,"answer":{"shares":[{"host_path":"/Users/me/app","tag":"doze-binds","name":"s1","read_only":true,"used_by":["web"]}]}}}"#
    );
    assert_eq!(decode::<Frame>(line(&listed).as_bytes()).unwrap(), listed);
}

#[test]
fn the_engine_socket_on_the_wire() {
    let sockets = Request {
        id: 44,
        op: Op::EngineSockets {
            paths: vec!["/var/run/docker.sock".into()],
        },
    };
    assert_eq!(
        line(&sockets),
        r#"{"id":44,"op":"engine-sockets","paths":["/var/run/docker.sock"]}"#
    );
    assert_eq!(
        decode::<Request>(line(&sockets).as_bytes()).unwrap(),
        sockets
    );
    let arrived = Frame::Event(Event::SocketConnection {
        socket: "/var/run/docker.sock".into(),
        stdio: StreamTicket("engine-socket.7".into()),
        container: Some("ryuk".into()),
    });
    assert_eq!(
        line(&arrived),
        r#"{"event":{"event":"socket-connection","socket":"/var/run/docker.sock","stdio":"engine-socket.7","container":"ryuk"}}"#
    );
    assert_eq!(decode::<Frame>(line(&arrived).as_bytes()).unwrap(), arrived);
    // The container is left out when the agent could not tell.
    let unknown: Frame = decode(
        br#"{"event":{"event":"socket-connection","socket":"/var/run/docker.sock","stdio":"engine-socket.8"}}"#,
    )
    .unwrap();
    assert!(matches!(
        unknown,
        Frame::Event(Event::SocketConnection {
            container: None,
            ..
        })
    ));
}

#[test]
fn file_events_on_the_wire() {
    let events = Request {
        id: 45,
        op: Op::FileEvents {
            paths: vec!["/Users/me/app/src/main.js".into()],
        },
    };
    assert_eq!(
        line(&events),
        r#"{"id":45,"op":"file-events","paths":["/Users/me/app/src/main.js"]}"#
    );
    assert_eq!(decode::<Request>(line(&events).as_bytes()).unwrap(), events);
    let raised = Frame::Ok {
        id: 45,
        answer: Answer::Raised(Raised {
            files: 1,
            directories: 0,
            skipped: 0,
        }),
    };
    assert_eq!(
        line(&raised),
        r#"{"ok":{"id":45,"answer":{"raised":{"files":1,"directories":0,"skipped":0}}}}"#
    );
    assert_eq!(decode::<Frame>(line(&raised).as_bytes()).unwrap(), raised);
}

#[test]
fn engine_ports_on_the_wire() {
    let ports = Request {
        id: 46,
        op: Op::EnginePorts {
            container: "builder".into(),
            ports: vec![EnginePort {
                port: 5000,
                name: "registry".into(),
            }],
        },
    };
    let golden = r#"{"id":46,"op":"engine-ports","container":"builder","ports":[{"port":5000,"name":"registry"}]}"#;
    assert_eq!(line(&ports), golden);
    assert_eq!(decode::<Request>(golden.as_bytes()).unwrap(), ports);
    // An empty list closes the container's listeners: it is sent, not left out.
    let none = Request {
        id: 47,
        op: Op::EnginePorts {
            container: "builder".into(),
            ports: Vec::new(),
        },
    };
    assert_eq!(
        line(&none),
        r#"{"id":47,"op":"engine-ports","container":"builder","ports":[]}"#
    );
    // A connection to one is the event an engine socket's connection is, named by the port's name.
    let arrived: Frame = decode(
        br#"{"event":{"event":"socket-connection","socket":"registry","stdio":"engine-socket.9","container":"builder"}}"#,
    )
    .unwrap();
    assert!(matches!(
        arrived,
        Frame::Event(Event::SocketConnection { ref socket, .. }) if socket == "registry"
    ));
}

#[test]
fn an_op_a_side_does_not_know_is_an_error_to_decode_never_a_panic() {
    // What an agent built before `engine-ports` sees of it, put the other way round: a decoder meets an op it
    // has no variant for. It is a decoding error, which the agent answers as a fault for that request's id.
    let later = br#"{"id":48,"op":"engine-ports-later","container":"builder","ports":[]}"#;
    assert!(decode::<Request>(later).is_err());
    // A port without its name is not a port.
    let nameless =
        br#"{"id":49,"op":"engine-ports","container":"builder","ports":[{"port":5000}]}"#;
    assert!(decode::<Request>(nameless).is_err());
}
