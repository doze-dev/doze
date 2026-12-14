//! A running container's listening ports on the wire: the agent's `listeners` (its open and its loopback-only
//! ports), and the control view's `loopback_only`, which an older engine does not send.
#![allow(clippy::unwrap_used)] // WHY: a test of fixed lines

use doze_containers_proto::control::ContainerView;
use doze_containers_proto::guest::{Answer, Frame, LISTENERS_FEATURE, Listeners, Op, Request};
use doze_containers_proto::wire::{decode, encode};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
fn listeners_on_the_wire() {
    assert_eq!(LISTENERS_FEATURE, "listeners");
    let ask = Request {
        id: 7,
        op: Op::Listeners {
            container: "c1".into(),
        },
    };
    assert_eq!(line(&ask), r#"{"id":7,"op":"listeners","container":"c1"}"#);
    let answer = Frame::Ok {
        id: 7,
        answer: Answer::Listeners(Listeners {
            open: vec![8080],
            loopback: vec![5173, 9229],
        }),
    };
    let text = r#"{"ok":{"id":7,"answer":{"listeners":{"open":[8080],"loopback":[5173,9229]}}}}"#;
    assert_eq!(line(&answer), text);
    assert_eq!(decode::<Frame>(text.as_bytes()).unwrap(), answer);
    // The older answer still reads as it did.
    let old = r#"{"ok":{"id":7,"answer":{"listening":[8080]}}}"#;
    assert_eq!(
        decode::<Frame>(old.as_bytes()).unwrap(),
        Frame::Ok {
            id: 7,
            answer: Answer::Listening(vec![8080])
        }
    );
}

#[test]
fn loopback_only_is_absent_from_an_older_engine_and_read_back_from_a_newer_one() {
    let digest = format!("sha256:{}", "cd".repeat(32));
    // An engine before the field wrote a view with `listening` alone: it reads with no loopback list.
    let old = format!(
        r#"{{"id":"a","name":"web","image":"node","image_digest":"{digest}","phase":"running","created_ms":1,"request":{{}},"sleep":{{"rule":"default"}},"listening":[]}}"#
    );
    let view: ContainerView = decode(old.as_bytes()).unwrap();
    assert_eq!(
        (view.listening.clone(), view.loopback_only.clone()),
        (Some(vec![]), None)
    );
    // Unknown, it is not written: the line is the older engine's.
    assert!(
        line(&view).ends_with(r#""listening":[]}"#),
        "{}",
        line(&view)
    );
    let newer = ContainerView {
        loopback_only: Some(vec![5173]),
        ..view
    };
    let text = line(&newer);
    assert!(
        text.ends_with(r#""listening":[],"loopback_only":[5173]}"#),
        "{text}"
    );
    assert_eq!(decode::<ContainerView>(text.as_bytes()).unwrap(), newer);
}
