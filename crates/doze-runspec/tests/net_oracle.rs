//! Checks the network model against what a real Docker engine did, scenario by scenario, from the recordings in
//! `tests/oracle/net-golden`.
//!
//! `tests/oracle/net.sh` makes the recordings (it needs a Docker engine; this test does not). Each scenario's steps
//! are replayed through [`doze_runspec::net::NetState`] from the same starting state, and then everything the
//! engine and the containers showed is compared: networks and addresses, interfaces and routes, the `/etc` files,
//! every name looked up, every connection tried. `LEFT` lists the differences left on purpose.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

#[path = "oracle/net_compare.rs"]
mod net_compare;
#[path = "oracle/net_replay.rs"]
mod net_replay;
#[path = "oracle/net_traffic.rs"]
mod net_traffic;

use std::fmt::Debug;
use std::path::Path;

use doze_runspec::Error;
use net_compare::Scene;
use net_replay::World;
use serde_json::Value;

/// Differences from Docker that are left as they are: scenario-name prefix, path part, and why.
const LEFT: &[(&str, &str, &str)] = &[(
    "subnet-overlaps-host-route",
    "reach[",
    "a network given the host's own subnet: Docker makes it, and then neither the host nor the bridge answers \
     from inside it. The model allows what the rules allow; `route_collisions` is what warns of this",
)];

/// What was compared for one scenario and what differed.
#[derive(Debug, Default)]
pub(crate) struct Report {
    case: String,
    compared: usize,
    diffs: Vec<(String, String)>,
}

impl Report {
    pub(crate) fn same<T: PartialEq + Debug + ?Sized>(&mut self, path: &str, docker: &T, ours: &T) {
        self.compared += 1;
        if docker != ours {
            let shown = format!(
                "{}: {path}\n    docker: {docker:?}\n    ours:   {ours:?}",
                self.case
            );
            self.diffs.push((path.to_owned(), shown));
        }
    }
}

pub(crate) fn strings(value: &Value) -> Vec<String> {
    let list = value.as_array().cloned().unwrap_or_default();
    list.iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

pub(crate) fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}

fn load(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// Replays the steps. Each must be accepted or refused as the engine did, and a refusal must be worded as its.
fn replay(case: &Value, world: &mut World, report: &mut Report) {
    for (at, step) in case["steps"].as_array().unwrap().iter().enumerate() {
        let args = strings(&step["args"]);
        let outcome: Result<(), Error> = match text(&step["kind"]) {
            "net" => world.create_network(&args, case),
            "run" => world.run(&args[0], &args[1..], case),
            "connect" => world.connect(&args, case),
            "disconnect" => {
                let id = world.boxes[&args[1]].id.clone();
                world.state.disconnect(&id, &args[0]);
                Ok(())
            }
            "rm" => {
                world.remove(&args[0]);
                Ok(())
            }
            "netrm" => world.state.remove_network(&args[0]),
            other => panic!("unknown step {other}"),
        };
        let path = format!("step[{at}] {} {}", text(&step["kind"]), args.join(" "));
        let refused = step["exit_code"] != 0;
        report.same(&format!("{path}: refused"), &refused, &outcome.is_err());
        if let (true, Err(error)) = (refused, &outcome) {
            // The engine names the endpoint by an id of its own making; ids are not compared.
            let (docker, ours) = (
                without_ids(text(&step["error"])),
                without_ids(&error.to_string()),
            );
            let found = if docker.contains(&ours) {
                ours.clone()
            } else {
                docker.clone()
            };
            report.same(&format!("{path}: message"), found.as_str(), ours.as_str());
        }
    }
}

/// A message with every 64-digit id replaced by `<id>`.
fn without_ids(message: &str) -> String {
    let is_id = |word: &str| word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit());
    let words = message.split_inclusive(['(', ')', ' ', '\n']);
    words
        .map(|word| {
            let bare = word.trim_end_matches(['(', ')', ' ', '\n']);
            if is_id(bare) {
                word.replace(bare, "<id>")
            } else {
                word.to_owned()
            }
        })
        .collect()
}

fn compare(case: &Value, engine: &Value) -> (Report, usize, usize) {
    let mut report = Report {
        case: text(&case["name"]).to_owned(),
        ..Report::default()
    };
    let mut world = net_replay::world(case, engine);
    replay(case, &mut world, &mut report);
    let scene = Scene {
        case,
        engine,
        world: &world,
    };
    net_compare::networks(&scene, &mut report);
    let rules = net_traffic::rules(&scene);
    let (mut lookups, mut verdicts) = (0, 0);
    for (name, made) in &world.boxes {
        net_compare::engine_view(&scene, name, made, &mut report);
        if case["probes"][name].is_object() {
            net_compare::inside_view(&scene, name, made, &mut report);
            lookups += net_traffic::lookups(&scene, name, made, &mut report);
            verdicts += net_traffic::reach(&scene, name, Some(made), &rules, &mut report);
        }
    }
    verdicts += net_traffic::reach(&scene, "engine-host", None, &rules, &mut report);
    let recorded: Vec<&String> = case["containers"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, c)| c["Running"] == true)
        .map(|(n, _)| n)
        .collect();
    let ours: Vec<&String> = world.boxes.keys().collect();
    report.same("containers running", &recorded, &ours);
    (report, lookups, verdicts)
}

#[test]
fn docker_networking_did_what_the_model_says() {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle/net-golden");
    let engine = load(&golden.join("_engine.json"));
    let mut paths: Vec<_> = std::fs::read_dir(&golden)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    paths.sort();
    let (mut cases, mut compared, mut lookups, mut verdicts) = (0, 0, 0, 0);
    let (mut failed, mut left, mut used) = (Vec::new(), Vec::new(), vec![false; LEFT.len()]);
    for path in paths
        .iter()
        .filter(|p| !p.file_name().unwrap().to_str().unwrap().starts_with('_'))
    {
        let (report, looked, tried) = compare(&load(path), &engine);
        cases += 1;
        compared += report.compared;
        lookups += looked;
        verdicts += tried;
        for (field, shown) in report.diffs {
            match LEFT
                .iter()
                .position(|(case, at, _)| report.case.starts_with(case) && field.contains(at))
            {
                Some(at) => {
                    used[at] = true;
                    left.push(shown);
                }
                None => failed.push(shown),
            }
        }
    }
    println!(
        "{cases} scenarios, {compared} fields compared ({lookups} lookups, {verdicts} reachability verdicts), \
         {} differences left on purpose, {} not",
        left.len(),
        failed.len()
    );
    for (entry, used) in LEFT.iter().zip(&used) {
        assert!(
            used,
            "LEFT entry {entry:?} matches nothing any more: remove it"
        );
    }
    assert!(cases >= 60, "only {cases} recordings found");
    assert!(failed.is_empty(), "\n{}\n", failed.join("\n"));
}
