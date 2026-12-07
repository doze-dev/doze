//! What track C1 added to the control protocol (additive; the protocol number stays 1): a container's `oom`, the
//! engine's word on whether the kernel killed it for want of memory. A line an older engine writes still reads,
//! with nothing said about memory, and writes back without it.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_containers_proto::control::ContainerView;
use doze_containers_proto::wire::{decode, encode};

/// The line up to the request, which is written out in full whatever was read.
fn head(line: &str) -> &str {
    line.split(r#""request""#).next().unwrap()
}

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

fn exited(extra: &str) -> String {
    let digest = format!("sha256:{}", "cd".repeat(32));
    format!(
        r#"{{"id":"a","name":"job","image":"busybox","image_digest":"{digest}","phase":"exited","exit_code":137{extra},"created_ms":1,"request":{{}},"sleep":{{"rule":"default"}}}}"#
    )
}

#[test]
fn an_older_engines_exit_reads_with_nothing_said_about_memory() {
    let old = exited("");
    let view: ContainerView = decode(old.as_bytes()).unwrap();
    assert_eq!((view.exit_code, view.oom), (Some(137), None));
    assert_eq!(head(&line(&view)), head(&old));
    assert!(!line(&view).contains("oom\":"));
}

#[test]
fn an_engine_that_says_oom_is_read_and_written_back_either_way() {
    for (said, oom) in [
        (r#","oom":true"#, Some(true)),
        (r#","oom":false"#, Some(false)),
    ] {
        let new = exited(said);
        let view: ContainerView = decode(new.as_bytes()).unwrap();
        assert_eq!(view.oom, oom);
        assert_eq!(head(&line(&view)), head(&new));
        assert_eq!(
            decode::<ContainerView>(line(&view).as_bytes()).unwrap(),
            view
        );
    }
}
