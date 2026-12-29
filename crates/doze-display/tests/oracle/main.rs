//! The differential test: every word the Go `internal/display` says over a generated input set (written by
//! `tools/display-oracle` into `tests/fixtures/display.jsonl`), said again by this crate and compared byte for byte.
//! Each line is one case: its kind, its input, and what Go said. A mismatch names the case and both answers. The state that
//! Go did not know was `stopping`; this crate has a look for that since, so the file says `drifting` in its place.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod console;
mod input;
mod instance;
mod numbers;
mod strings;

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{Value, json};

/// Where `~` stands in every case: the oracle sets `$HOME` to this.
pub(crate) const HOME: &str = "/home/dev";

/// The clock every case is read at: 2026-10-11 14:04:40 UTC.
pub(crate) fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_791_727_480)
}

/// A time written as nanoseconds since the Unix epoch.
pub(crate) fn time(ns: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_nanos(u64::try_from(ns).expect("a time after 1970"))
}

/// The nanoseconds of a time, as the oracle writes them.
pub(crate) fn nanos(t: SystemTime) -> i64 {
    i64::try_from(t.duration_since(UNIX_EPOCH).expect("after 1970").as_nanos()).expect("fits")
}

/// A float's bits, every NaN written as one, as the oracle writes them.
pub(crate) fn bits(v: f64) -> u64 {
    if v.is_nan() {
        f64::NAN.to_bits()
    } else {
        v.to_bits()
    }
}

/// What this crate says for a case, in the shape the oracle wrote Go's answer in.
fn say(case: &str, input: &Value) -> Value {
    match case {
        "snap" => instance::snapshot(input),
        "clean" | "level" | "fuzzy" | "short_run" | "tilde" | "humanise" | "action_key"
        | "notices" | "parse_float" | "banner" => strings::say(case, input),
        "int" | "duration" | "float" | "span" | "series" => numbers::say(case, input),
        "event" | "history" => instance::journal(case, input),
        "console" => console::say(input),
        other => panic!("the oracle wrote a case this test does not know: {other}"),
    }
}

#[test]
fn says_what_go_says() {
    let golden = include_str!("../fixtures/display.jsonl");
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut wrong = Vec::new();
    for (n, line) in golden.lines().enumerate() {
        let case: Value = serde_json::from_str(line).expect("a JSON line");
        let kind = case["case"].as_str().expect("a case kind");
        *counts.entry(kind.to_owned()).or_default() += 1;
        let got = say(kind, &case["in"]);
        let want = owner_rules(kind, &case["in"], case["out"].clone());
        if got != want {
            wrong.push(format!(
                "line {} ({kind}) in {}\n   go: {}\n rust: {got}",
                n + 1,
                case["in"],
                want
            ));
        }
    }
    let total: usize = counts.values().sum();
    println!("{total} cases: {counts:?}");
    assert!(total > 10_000, "the golden holds only {total} cases");
    assert!(
        wrong.is_empty(),
        "{} of {total} cases differ from Go; the first:\n{}",
        wrong.len(),
        wrong[..wrong.len().min(20)].join("\n")
    );
}

/// Where doze says something else on purpose, Go's answer is rewritten to it before comparing; everything else must
/// match as Go said it.
///
/// - Only a module's page is customised, and only by what it declares: an app, a task, an outside service (or an
///   instance of no kind) gets the standard tabs, whatever console or web address it carries. Go gave any non-task
///   with a console its console tabs, and any service with a web address a web tab.
/// - A failed instance past its budget of failures in a row is said to have been given up on ("gave up after 4 in a
///   row"), not "try 4 of 3" (the failure brakes).
/// - An instance whose last sync did not finish looks `tainted` (`!`, bad) unless it is crashing or failed, off,
///   paused or a task, and counts as trouble: one word on every surface (one fact, one owner). Go's
///   `LookOf` had no such look, and its CLI said it apart from the app.
/// - One that is meant to run all the time and that nothing which a visit wakes needs is not said to start when needed: it
///   says what wakes it (2026-12-26: orders stayed "placed" after `doze sleep`). Which those are is
///   [`doze_display::left_asleep`], with a test of its own.
/// - What a saved file stopped was restarted, not put to sleep ([`restarted`]).
/// - An address is made by the daemon's one rule, not Go's first-colon split ([`one_address`]).
fn owner_rules(kind: &str, input: &Value, mut out: Value) -> Value {
    if kind == "event" {
        restarted(input, &mut out);
    }
    if kind != "snap" {
        return out;
    }
    tainted(input, &mut out);
    let Some(insts) = input["instances"].as_array() else {
        return out;
    };
    let snap = input::SnapIn::deserialize(input)
        .expect("a snapshot")
        .snapshot();
    let left = doze_display::left_asleep(&snap);
    let Some(each) = out["each"].as_array_mut() else {
        return out;
    };
    for (v, o) in insts.iter().zip(each.iter_mut()) {
        gave_up(v, o);
        let name = v["name"].as_str().unwrap_or("");
        if left.contains(&name) && o["because"] == "starts when needed" {
            o["because"] = format!("only a connection to it wakes it, or doze wake {name}").into();
        }
        one_address(v, o);
        let tabs: &[&str] = match v["kind"].as_str().unwrap_or("") {
            "module" => continue,
            "task" => &["last run", "logs"],
            "" => &["overview", "logs"],
            _ => &["logs"],
        };
        o["tabs"] = tabs.iter().map(|t| json!([t, t])).collect();
    }
    out
}

/// An address is made by one rule, the daemon's (`doze_display::addr`): the port after the last colon, an `http://` taken
/// off, an IPv6 address left whole. Go split at the first colon, so `http://localhost:8080` under a name read
/// `name://localhost:8080` and `[::1]:5432` read `name::1]:5432` (one fact, one owner).
fn one_address(v: &Value, o: &mut Value) {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_owned();
    let ours = doze_display::addr::address_for(&s("domain"), &s("endpoint"));
    let Some(go) = o["address"]
        .as_str()
        .map(str::to_owned)
        .filter(|g| !g.is_empty() && *g != ours)
    else {
        return;
    };
    if let Some(fields) = o.as_object_mut() {
        for f in fields.values_mut() {
            if f.as_str() == Some(go.as_str()) {
                *f = Value::String(ours.clone());
            }
        }
    }
}

/// The stop of a restart for a saved file: Go said "went to sleep (server.ts changed)".
fn restarted(input: &Value, out: &mut Value) {
    if input["kind"] == "sleep" && input["cause"] == "watch" {
        let why = out["cause_words"].as_str().unwrap_or("");
        out["sentence"] = format!("restarted: {why}").into();
    }
}

/// The failure brakes' words over Go's, for an instance doze gave up on.
fn gave_up(v: &Value, o: &mut Value) {
    let (count, max) = (
        v["restart_count"].as_i64().unwrap_or(0),
        v["restart_max"].as_i64().unwrap_or(0),
    );
    if v["state"].as_str() != Some("failed") || max <= 0 || count <= max {
        return;
    }
    let (go, ours) = (
        format!("try {count} of {max}"),
        format!("gave up after {count} in a row"),
    );
    if let Some(fields) = o.as_object_mut() {
        for f in fields.values_mut() {
            if let Some(s) = f.as_str().filter(|s| s.contains(&go)) {
                *f = Value::String(s.replace(&go, &ours));
            }
        }
    }
}

/// The tainted look over Go's: the instance's own look, each `needs` line that names it, and the tally.
fn tainted(input: &Value, out: &mut Value) {
    const LOOK: [&str; 3] = ["tainted", "!", "bad"];
    let Some(insts) = input["instances"].as_array() else {
        return;
    };
    for (i, v) in insts.iter().enumerate() {
        let go = out["each"][i]["look"][0].as_str().unwrap_or("").to_owned();
        // Go's buckets in the tally: awake, dozing, waking, asleep; trouble is the seventh.
        let bucket = match go.as_str() {
            "awake" => 0,
            "dozing" => 1,
            "waking" => 2,
            "asleep" => 3,
            _ => continue,
        };
        if v["tainted"] != json!(true) || v["kind"] == json!("task") {
            continue;
        }
        out["each"][i]["look"] = json!(LOOK);
        let name = v["name"].clone();
        for each in out["each"].as_array_mut().into_iter().flatten() {
            for need in each["needs"].as_array_mut().into_iter().flatten() {
                if need[0] == name && need[1] == json!(true) {
                    need[2] = json!(LOOK);
                    need[3] = json!("!");
                }
            }
        }
        for (k, d) in [(bucket, -1), (6, 1)] {
            let n = out["tally"][k].as_i64().unwrap_or(0) + d;
            out["tally"][k] = json!(n);
        }
    }
}
