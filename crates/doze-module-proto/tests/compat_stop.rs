//! A process's declared stop grace (protocol minor 3) across builds: what a 2.2 module plans reads in 2.3 with no
//! grace (the host gives its default), and what a 2.3 module plans reads in a 2.2 host with the rest of it intact.
#![allow(clippy::unwrap_used)]

use doze_module_proto::msg;
use doze_module_proto::msg::run::{Plan, Process, Ready, StopHow};
use minicbor::{Decode, Encode};
use std::collections::BTreeMap;

/// A process as a 2.2 build has it: every field up to `stop`.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
struct Process22 {
    #[n(0)]
    name: String,
    #[n(1)]
    program: String,
    #[n(2)]
    #[cbor(default)]
    args: Vec<String>,
    #[n(3)]
    #[cbor(default)]
    env: BTreeMap<String, String>,
    #[n(4)]
    dir: Option<String>,
    #[n(5)]
    #[cbor(default)]
    after: Vec<String>,
    #[n(6)]
    ready: Option<Ready>,
    #[n(7)]
    #[cbor(default)]
    hooks: Vec<Vec<String>>,
    #[n(8)]
    stop: Option<StopHow>,
}

#[derive(Debug, Clone, PartialEq, Encode, Decode)]
struct Plan22 {
    #[n(0)]
    processes: Vec<Process22>,
}

fn across<A: Encode<()>, B: for<'b> Decode<'b, ()>>(a: &A) -> B {
    msg::decode(&msg::encode(a).unwrap()).unwrap()
}

fn old(name: &str) -> Process22 {
    Process22 {
        name: name.into(),
        program: "/bin/valkey-server".into(),
        args: vec!["--port".into(), "0".into()],
        env: BTreeMap::new(),
        dir: None,
        after: vec![],
        ready: Some(Ready::Socket("/s".into())),
        hooks: vec![],
        stop: Some(StopHow::Terminate),
    }
}

#[test]
fn a_2_2_plan_reads_in_2_3_with_no_grace_declared() {
    let p: Plan = across(&Plan22 {
        processes: vec![old("cache")],
    });
    let cache = p.processes.first().unwrap();
    assert_eq!(cache.stop, Some(StopHow::Terminate));
    assert_eq!(cache.stop_grace_ms, None, "the host's default");
}

#[test]
fn a_2_3_plan_reads_in_2_2_without_its_grace() {
    let new = Plan {
        processes: vec![Process {
            name: "db".into(),
            program: "/bin/postgres".into(),
            args: vec![],
            env: BTreeMap::new(),
            dir: Some("/d".into()),
            after: vec![],
            ready: None,
            hooks: vec![],
            stop: Some(StopHow::Interrupt),
            stop_grace_ms: Some(30_000),
            notify: false,
        }],
    };
    let p: Plan22 = across(&new);
    let db = p.processes.first().unwrap();
    assert_eq!(
        (db.name.as_str(), db.dir.as_deref(), db.stop.clone()),
        ("db", Some("/d"), Some(StopHow::Interrupt))
    );
    let back: Plan = across(&p);
    assert_eq!(back.processes.first().unwrap().stop_grace_ms, None);
}
