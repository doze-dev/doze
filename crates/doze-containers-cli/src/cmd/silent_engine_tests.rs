//! The commands that only read, against an engine that hangs before its hello, one that hangs after it, and none: each of
//! them ends within its limit with the code of an engine that cannot be used, and says so.
#![allow(clippy::unwrap_used)]

use super::scripted::{Scripted, always, container, known};
use doze_containers_client::patience::{HELLO_WITHIN, LOOKS_WITHIN};
use serde_json::json;
use std::time::{Duration, Instant};

const READS: [&[&str]; 9] = [
    &["ls"],
    &["ls", "-o", "json"],
    &["inspect", "web"],
    &["status"],
    &["logs", "web"],
    &["logs", "-f", "web"],
    &["images"],
    &["volume", "ls"],
    &["disk"],
];

/// What a hung engine is asked by them.
const ASKED: [&str; 8] = [
    "engine.status",
    "container.list",
    "container.inspect",
    "container.logs",
    "image.list",
    "volume.list",
    "disk.usage",
    "disk.reclaim",
];

fn engine(tag: &str) -> Scripted {
    let web = container("web", "running", json!({}));
    let mut lines = vec![always("container.list", json!({"containers": [web]}))];
    lines.extend(known(&web));
    Scripted::new(tag, &lines)
}

/// Each of [`READS`] on the engine that `breaks` makes, all at once: how long it took, its code and what it said.
fn each(tag: &str, breaks: fn(&mut Scripted)) -> Vec<(String, Duration, u8, String)> {
    let one = |(n, args): (usize, &'static [&'static str])| {
        let tag = format!("{tag}{n}");
        std::thread::spawn(move || {
            let mut s = engine(&tag);
            breaks(&mut s);
            let since = Instant::now();
            let (code, out, err) = s.dzc(args);
            let said = format!("{out}|{err}");
            (args.join(" "), since.elapsed(), code, said)
        })
    };
    let all: Vec<_> = READS.into_iter().enumerate().map(one).collect();
    all.into_iter().map(|t| t.join().unwrap()).collect()
}

/// `rows` ended within `limit`, with nothing on standard output and `says` on the other.
fn end(rows: Vec<(String, Duration, u8, String)>, limit: Duration, says: &str) {
    for (args, took, code, said) in rows {
        let row = format!("{args}: code {code} in {took:?}: {said}");
        assert_eq!(code, 10, "{row}");
        assert!(took < limit + Duration::from_secs(5), "{row}");
        assert!(said.starts_with('|') && said.contains(says), "{row}");
    }
}

#[test]
fn one_that_says_no_hello() {
    let rows = each("mute", |s| s.engine.hold("hello"));
    end(rows, HELLO_WITHIN, "does not answer");
}

#[test]
fn one_that_says_hello_and_no_more() {
    let rows = each("stuck", |s| {
        ASKED.iter().for_each(|op| s.engine.hold(op));
    });
    end(rows, LOOKS_WITHIN, "does not answer");
}

#[test]
fn one_that_is_gone() {
    let rows = each("gone", |s| s.stops());
    end(rows, Duration::ZERO, "containers need doze's engine");
}
