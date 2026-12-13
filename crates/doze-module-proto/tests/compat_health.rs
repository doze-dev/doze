//! A process's `notify` and the health report (minor 6) across builds: a 2.5 module's plan reads in a 2.6 host with
//! no channel asked for; a 2.6 module's plan reads in a 2.5 host with every older field intact (that host gives the
//! process a null stdin, and the SDK's reporter finds no channel); a report's level added later reads as unknown, not
//! as an error.
#![allow(clippy::unwrap_used)]

use doze_module_proto::msg;
use doze_module_proto::msg::health::{Condition, Fix, Level, Report};
use doze_module_proto::msg::run::{Plan, Process, Ready, StopHow};
use doze_module_proto::version::{CURRENT, Version, negotiate};
use minicbor::{Decode, Encode};
use std::collections::BTreeMap;

/// A process as a 2.5 build has it: every field up to `stop_grace_ms`.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
struct Process25 {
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
    #[n(9)]
    stop_grace_ms: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Encode, Decode)]
struct Plan25 {
    #[n(0)]
    processes: Vec<Process25>,
}

fn across<A: Encode<()>, B: for<'b> Decode<'b, ()>>(a: &A) -> B {
    msg::decode(&msg::encode(a).unwrap()).unwrap()
}

fn serve(notify: bool) -> Process {
    Process {
        name: "broker".into(),
        program: "/bin/doze-kafka".into(),
        args: vec!["serve".into()],
        env: BTreeMap::new(),
        dir: None,
        after: vec![],
        ready: Some(Ready::Tcp("127.0.0.1:9092".into())),
        hooks: vec![],
        stop: Some(StopHow::Terminate),
        stop_grace_ms: Some(10_000),
        notify,
    }
}

#[test]
fn a_2_5_plan_reads_in_2_6_with_no_channel_asked_for() {
    let old = Plan25 {
        processes: vec![Process25 {
            name: "cache".into(),
            program: "/bin/valkey-server".into(),
            args: vec![],
            env: BTreeMap::new(),
            dir: None,
            after: vec![],
            ready: Some(Ready::Socket("/s".into())),
            hooks: vec![],
            stop: None,
            stop_grace_ms: None,
        }],
    };
    let p: Plan = across(&old);
    assert!(!p.processes.first().unwrap().notify);
}

#[test]
fn a_2_6_plan_reads_in_2_5_with_the_rest_intact() {
    let new = Plan {
        processes: vec![serve(true)],
    };
    let p: Plan25 = across(&new);
    let back: Plan = across(&p);
    assert_eq!(back.processes, vec![serve(false)], "only notify is lost");
}

/// A report as a later build may send it: a third level.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
enum LevelLater {
    #[n(0)]
    Warn,
    #[n(1)]
    Bad,
    #[n(2)]
    Notice,
}

#[derive(Debug, Clone, PartialEq, Encode, Decode)]
struct ConditionLater {
    #[n(0)]
    id: String,
    #[n(1)]
    level: Option<LevelLater>,
    #[n(2)]
    title: String,
    #[n(3)]
    detail: String,
    #[n(4)]
    fix: Option<Fix>,
    #[n(5)]
    doc: Option<String>,
    /// A field added later.
    #[n(6)]
    since: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Encode, Decode)]
struct ReportLater {
    #[n(0)]
    conditions: Vec<ConditionLater>,
}

#[test]
fn a_level_or_field_added_later_reads_as_unknown_not_as_an_error() {
    let later = ReportLater {
        conditions: vec![
            ConditionLater {
                id: "x".into(),
                level: Some(LevelLater::Notice),
                title: "something new".into(),
                detail: String::new(),
                fix: None,
                doc: None,
                since: Some(7),
            },
            ConditionLater {
                id: "partition_offline".into(),
                level: Some(LevelLater::Bad),
                title: "2 partitions are offline".into(),
                detail: "orders-0".into(),
                fix: Some(Fix::Restart),
                doc: None,
                since: None,
            },
        ],
    };
    let r: Report = across(&later);
    let [first, second] = r.conditions.as_slice() else {
        unreachable!("{r:?}")
    };
    assert_eq!((first.level, first.severity()), (None, Level::Warn));
    assert_eq!(
        second,
        &Condition::bad("partition_offline", "2 partitions are offline")
            .detail("orders-0")
            .fix(Fix::Restart)
    );
    assert_eq!(
        across::<_, Report>(&Report::default()),
        Report::default(),
        "an empty report is nothing wrong"
    );
}

#[test]
fn minor_6_is_where_notify_begins() {
    assert!(CURRENT.has(6));
    let old_host = negotiate(CURRENT, Version { major: 2, minor: 5 }, false).unwrap();
    assert!(!old_host.has(6), "an older host gives no channel");
}
