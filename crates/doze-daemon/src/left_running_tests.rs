//! What of a stack's containers is taken for left running, and how it ends, against the scripted engine.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::after_stop::State;

use super::{Done, LeftContainer, NotStopped, Pace, look, stop};
use crate::container::reset_tests::{
    OURS, Scratch, always, asked, done, fault, made, ours, start_in, volumes,
};
use doze_config::Config;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const HCL: &str = r#"stack = "shop"
container "db" {
  image = "postgres:17"
}
container "common" {
  image  = "valkey:9"
  shared = true
}
"#;

/// web needs api, which needs db; alone is by itself.
const FOUR: &str = r#"stack = "shop"
container "db" {
  image = "postgres:17"
}
container "api" {
  image = "api:1"
  after = [container.db]
}
container "web" {
  image = "web:1"
  after = [container.api]
}
container "alone" {
  image = "alone:1"
}
"#;

struct Case {
    dir: Scratch,
    cfg: Config,
    fake: FakeEngine,
}

/// The stack, with an engine that answers `stop` and has db's container in `phase`, with `labels`.
fn case(tag: &str, (phase, labels): (&str, &Value), stop: &Value) -> Case {
    let mut its = made(OURS, "shop-db", labels);
    its["ok"]["container"]["phase"] = json!(phase);
    let lines = [
        always("container.inspect", &its),
        always("volume.list", &volumes(&[])),
        always("container.stop", stop),
    ];
    with(tag, HCL, &lines)
}

/// The stack of `hcl`, with an engine that answers by `lines`.
fn with(tag: &str, hcl: &str, lines: &[String]) -> Case {
    let dir = Scratch::new(tag);
    let project = dir.0.join("shop");
    std::fs::create_dir_all(&project).unwrap();
    let home = dir.0.join("home");
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), home.to_string_lossy().into_owned())]);
    let path = project.join("doze.hcl").to_string_lossy().into_owned();
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(hcl, &path, o, false)
    })
    .unwrap();
    let run = crate::container::engine_socket(&home);
    let fake = start_in(run.parent().unwrap(), lines);
    std::fs::create_dir_all(dir.0.join("data/run")).unwrap();
    // A daemon ran.
    std::fs::write(dir.0.join("data/run/doze.log"), "").unwrap();
    Case { dir, cfg, fake }
}

/// The engine's line for the container of `block`, which runs.
fn runs(block: &str) -> String {
    let name = format!("shop-{block}");
    let labels = json!({"dev.doze.stack": "shop", "dev.doze.block": block});
    let mut its = made(OURS, &name, &labels);
    its["ok"]["container"]["phase"] = json!("running");
    json!({"on": "container.inspect", "when": {"container": name}, "repeat": true, "frames": [its]})
        .to_string()
}

/// The engine's phase of the container, and whose it is → what is left, and that `stop` stops that and no more.
#[test]
fn a_container_that_is_up_is_left_running_and_ends_in_its_own_time() {
    let its = |asleep| {
        Some(LeftContainer {
            block: "db".into(),
            container: "shop-db".into(),
            asleep,
        })
    };
    let others = json!({"dev.doze.stack": "market", "dev.doze.block": "db"});
    for (n, (phase, labels, want)) in [
        ("running", ours(), its(false)),
        ("waking", ours(), its(false)),
        ("asleep", ours(), its(true)),
        ("exited", ours(), None),
        ("created", ours(), None),
        ("running", others, None),
        // One that somebody made by hand with that name.
        ("running", json!({}), None),
    ]
    .into_iter()
    .enumerate()
    {
        let c = case(&format!("lr{n}"), (phase, &labels), &done());
        let data = c.dir.0.join("data");
        let left = look(&data, Some(&c.cfg));
        assert_eq!(left.containers.first(), want.as_ref(), "{phase} {labels}");
        assert!(
            left.containers.len() <= 1,
            "the shared one is not this stack's"
        );
        assert!(
            !c.fake.ops().contains(&"container.stop".to_owned()),
            "a look stops nothing"
        );

        let did = stop(&data, Some(&c.cfg), Pace::InOrder, &mut |_| {}).unwrap();
        let stops = c
            .fake
            .seen()
            .into_iter()
            .filter(|l| l.contains("container.stop"));
        let stops: Vec<String> = stops.collect();
        assert_eq!(stops.len(), usize::from(want.is_some()), "{phase} {labels}");
        // Its own time to stop, which the engine knows: a limit named here would cut a database short.
        assert!(
            stops
                .iter()
                .all(|s| s.contains("shop-db") && !s.contains("grace_secs"))
        );
        assert_eq!((did.said.len(), did.ended), (stops.len(), want.is_some()));
        assert!(
            !c.fake
                .ops()
                .iter()
                .any(|o| o.contains("remove") || o.contains("kill"))
        );
    }
}

#[test]
fn one_that_does_not_stop_is_said_and_an_engine_that_does_not_run_is_not_asked() {
    let refuses = fault("internal", "the VM is busy");
    let c = case("lr-no", ("running", &ours()), &refuses);
    let data = c.dir.0.join("data");
    let Err(NotStopped::Containers { why, .. }) =
        stop(&data, Some(&c.cfg), Pace::InOrder, &mut |_| {})
    else {
        panic!("it was said to have stopped");
    };
    assert!(
        why.contains("shop-db") && why.contains("the VM is busy"),
        "{why}"
    );
    drop(c.fake);
    let left = look(&data, Some(&c.cfg));
    assert_eq!((left.containers, left.unknown), (Vec::new(), None));
}

/// As a daemon's own end: an app writes its last to a database that is still there.
#[test]
fn each_ends_after_what_needs_it() {
    let mut lines: Vec<String> = ["db", "api", "web", "alone"].map(runs).to_vec();
    lines.push(always("container.stop", &done()));
    let c = with("lr-order", FOUR, &lines);
    stop(
        &c.dir.0.join("data"),
        Some(&c.cfg),
        Pace::InOrder,
        &mut |_| {},
    )
    .unwrap();
    let stops = asked(&c.fake, "container.stop");
    let mut stops: Vec<&str> = stops
        .iter()
        .map(|v| v["container"].as_str().unwrap())
        .collect();
    stops[..2].sort_unstable();
    assert_eq!(stops, ["shop-alone", "shop-web", "shop-api", "shop-db"]);
}

/// One that fails keeps none of the others from ending, and what did is said.
#[test]
fn one_that_fails_is_said_with_those_that_ended() {
    let mut lines: Vec<String> = ["db", "api", "web", "alone"].map(runs).to_vec();
    let no = fault("internal", "the VM is busy");
    lines.push(
        json!({"on": "container.stop", "when": {"container": "shop-api"}, "frames": [no]})
            .to_string(),
    );
    lines.push(always("container.stop", &done()));
    let c = with("lr-one", FOUR, &lines);
    let Err(NotStopped::Containers { why, done, blocks }) = stop(
        &c.dir.0.join("data"),
        Some(&c.cfg),
        Pace::InOrder,
        &mut |_| {},
    ) else {
        panic!("all were said to have stopped");
    };
    let runs: Vec<&str> = blocks
        .iter()
        .filter(|b| b.state != State::Stopped)
        .map(|b| b.name.as_str())
        .collect();
    assert_eq!(runs, ["api"], "{blocks:?}");
    assert_eq!(blocks.len(), 4, "{blocks:?}");
    assert!(
        why.contains("shop-api") && !why.contains("shop-db"),
        "{why}"
    );
    assert!(
        done.ended && done.said[0].contains("shop-alone, shop-web, shop-db"),
        "{done:?}"
    );
}

/// An engine that runs and fails, or says nothing: nobody knows what is up, and that is said once, soon, whatever the
/// number of containers.
#[test]
fn an_engine_that_does_not_say_is_said_and_asked_no_more() {
    let broken = always("container.inspect", &fault("internal", "the disk is full"));
    let silent = json!({"on": "container.inspect", "repeat": true, "frames": []}).to_string();
    for (tag, line, says) in [
        ("lr-err", broken, "the disk is full"),
        (
            "lr-slow",
            silent,
            "does not answer: it said nothing for 5s\nfix: ",
        ),
    ] {
        let c = with(tag, FOUR, &[line, always("container.stop", &done())]);
        let data = c.dir.0.join("data");
        let since = std::time::Instant::now();
        let left = look(&data, Some(&c.cfg));
        assert!(since.elapsed() < 2 * super::LOOKS_WITHIN, "{tag}");
        assert!(left.containers.is_empty());
        assert!(left.unknown.unwrap().contains(says), "{tag}");
        assert_eq!(asked(&c.fake, "container.inspect").len(), 1, "{tag}");
        let Err(NotStopped::Containers { why, done, blocks }) =
            stop(&data, Some(&c.cfg), Pace::InOrder, &mut |_| {})
        else {
            panic!("{tag}: it was said to have stopped");
        };
        let none = ["shop-db", "shop-api", "shop-web", "shop-alone"].join(", ");
        assert!(
            why.contains(&format!("whether {none} still run is not known: ")),
            "{why}"
        );
        assert_eq!(done, Done::default());
        assert_eq!(blocks.len(), 4, "{blocks:?}");
        assert!(blocks.iter().all(|b| b.state == State::NotKnown));
        assert!(asked(&c.fake, "container.stop").is_empty());
    }
}

/// `doze down --now` with an engine that answers: a container has two seconds there. One that was being put to sleep already
/// is not cut short: its usual ten seconds are waited for, and one that takes longer goes on stopping, which is said as that.
#[test]
fn a_container_that_takes_its_time_is_waited_for_and_said_to_stop() {
    let c = case("lr-deaf", ("running", &ours()), &done());
    let data = c.dir.0.join("data");
    let now = || {
        let since = std::time::Instant::now();
        let mut said = Vec::new();
        let did = stop(&data, Some(&c.cfg), Pace::Now, &mut |line| said.push(line));
        (did, said, since.elapsed())
    };
    c.fake.hold("container.stop");
    let (done, said, took) = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(9));
            c.fake.let_go("container.stop");
        });
        now()
    });
    assert!(done.unwrap().ended && took >= std::time::Duration::from_secs(8));
    assert!(
        said.iter().any(|l| l.contains("waiting for shop-db")),
        "{said:?}"
    );
    c.fake.hold("container.stop");
    let (done, _, took) = now();
    let Err(NotStopped::Containers { why, blocks, .. }) = done else {
        panic!("it was said to have stopped");
    };
    assert!(
        took < super::ENDS_WITHIN + std::time::Duration::from_secs(4),
        "{took:?}"
    );
    assert!(
        why.contains("shop-db, which still stops") && !why.contains("answers"),
        "{why}"
    );
    assert_eq!(blocks[0].state, State::StillRuns);
    let stops = asked(&c.fake, "container.stop");
    assert!(
        !stops.is_empty() && stops.iter().all(|s| s["grace_secs"] == 2),
        "{stops:?}"
    );
    c.fake.let_go("container.stop");
}

/// With an engine that says nothing: a project that never ran is not asked about, and one that is off is not in the list
/// for programs, unless a daemon wrote down that it did not stop.
#[test]
fn what_never_ran_or_is_off_is_not_said_to_run() {
    use crate::not_stopped::{MayRun, note};
    let hcl = FOUR.replace(
        "container \"alone\" {",
        "container \"alone\" {\n  enabled = false",
    );
    let c = with(
        "lr-off",
        &hcl,
        &[always("container.inspect", &fault("internal", "busy"))],
    );
    let data = c.dir.0.join("data");
    let run = data.join("run");
    let names = || match stop(&data, Some(&c.cfg), Pace::Now, &mut |_| {}) {
        Err(NotStopped::Containers { blocks, .. }) => {
            blocks.into_iter().map(|b| b.name).collect::<Vec<_>>()
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(names(), ["api", "db", "web"]);
    let left = MayRun::Container {
        name: "shop-alone".into(),
        id: OURS.into(),
    };
    note(&run, c.fake.socket(), &[], vec![left]).unwrap();
    assert_eq!(names(), ["alone", "api", "db", "web"]);
    crate::not_stopped::forget(&run).unwrap();
    std::fs::remove_file(run.join("doze.log")).unwrap();
    let asked_before = c.fake.ops().len();
    assert_eq!(
        stop(&data, Some(&c.cfg), Pace::InOrder, &mut |_| {}),
        Ok(Done::default())
    );
    assert_eq!(c.fake.ops().len(), asked_before, "nothing is asked");
}

/// What a daemon wrote down that it could not stop is stopped, whether doze.hcl names it or does not even load: a container
/// by its id, those of a module instance by their label. Once all is down the note is gone.
#[test]
fn what_a_daemon_could_not_stop_is_stopped_with_no_doze_hcl() {
    use crate::not_stopped::{MayRun, names, note};
    let its = made(OURS, "shop-old", &json!({}));
    let mut owned = made("0e1", "k8s", &json!({"dev.doze.owner": "kube/dev.shop"}));
    owned["ok"]["container"]["phase"] = json!("running");
    let mut old = its;
    old["ok"]["container"]["phase"] = json!("asleep");
    let listed = json!({"ok": {"containers": [owned["ok"]["container"]]}});
    let lines = [
        json!({"on": "container.inspect", "when": {"container": OURS}, "repeat": true, "frames": [old]}).to_string(),
        json!({"on": "container.inspect", "when": {"container": "shop-old"}, "repeat": true, "frames": [old]}).to_string(),
        json!({"on": "container.inspect", "when": {"container": "k8s"}, "repeat": true, "frames": [owned]}).to_string(),
        always("container.list", &listed),
        always("container.stop", &done()),
    ];
    let c = with("lr-note", HCL, &lines);
    let data = c.dir.0.join("data");
    let run = data.join("run");
    let left = [
        MayRun::Container {
            name: "shop-old".into(),
            id: OURS.into(),
        },
        MayRun::Of("kube/dev.shop".into()),
    ];
    note(&run, c.fake.socket(), &[], left.to_vec()).unwrap();
    assert_eq!(look(&data, None).containers.len(), 2);
    let did = stop(&data, None, Pace::InOrder, &mut |_| {}).unwrap();
    assert!(did.ended && did.said[0].contains("shop-old"), "{did:?}");
    assert_eq!(asked(&c.fake, "container.stop").len(), 2);
    assert!(names(&run).is_empty(), "it is done");
    // An engine that says nothing leaves it as it is, for the next.
    note(&run, c.fake.socket(), &[], left.to_vec()).unwrap();
    c.fake.hold("container.inspect");
    let Err(NotStopped::Containers { why, .. }) = stop(&data, None, Pace::Now, &mut |_| {}) else {
        panic!("it was said to have stopped");
    };
    assert!(why.contains("shop-old"), "{why}");
    assert_eq!(names(&run).len(), 2);
}

/// An engine that was killed leaves its virtual machine and the containers in it: they are not said to be stopped, and only
/// a stop connects, which starts the engine where the system does that.
#[test]
fn containers_of_an_engine_that_was_killed_are_not_said_to_be_stopped() {
    let c = case("lr-killed", ("running", &ours()), &done());
    let data = c.dir.0.join("data");
    let run = c.fake.socket().parent().unwrap().to_owned();
    drop(c.fake);
    let _ = std::fs::remove_file(run.join("daemon.lock"));
    let machine = std::fs::File::create(run.join("vmm.lock")).unwrap();
    machine.lock().unwrap();
    let left = look(&data, Some(&c.cfg));
    assert!(left.unknown.unwrap().contains("its virtual machine does"));
    let Err(NotStopped::Containers { why, .. }) =
        stop(&data, Some(&c.cfg), Pace::InOrder, &mut |_| {})
    else {
        panic!("it was said to have stopped");
    };
    assert!(why.contains("shop-db"), "{why}");
    // The machine is gone too, and with it all that ran. Said, and not only dropped: a program that another test starts at
    // this moment has the file too.
    machine.unlock().unwrap();
    assert_eq!(look(&data, Some(&c.cfg)), super::Left::default());
    stop(&data, Some(&c.cfg), Pace::InOrder, &mut |_| {}).unwrap();
}

/// Another folder has the same stack name and block, and nothing says which of the two made it.
#[test]
fn one_that_may_be_another_projects_is_said_and_left() {
    let c = case("lr-whose", ("running", &ours()), &done());
    let hcl = c.dir.0.join("other/doze.hcl");
    std::fs::create_dir_all(hcl.parent().unwrap()).unwrap();
    std::fs::write(&hcl, HCL).unwrap();
    doze_projects::update(&c.dir.0.join("home/projects/other"), |r| {
        r.config = hcl.to_string_lossy().into_owned();
        r.name = "shop".into();
    })
    .unwrap();
    let data = c.dir.0.join("data");
    let left = look(&data, Some(&c.cfg));
    assert!(left.containers.is_empty());
    let (block, why) = &left.unsure[0];
    assert!(
        block == "db" && why.contains("shop-db") && why.contains("/other"),
        "{why}"
    );
    let did = stop(&data, Some(&c.cfg), Pace::InOrder, &mut |_| {}).unwrap();
    assert!(
        !did.ended && did.said[0].starts_with("not stopped: "),
        "{did:?}"
    );
    assert!(asked(&c.fake, "container.stop").is_empty());
}

/// While somebody stops it, what is left is said to be stopping, not stopped.
#[test]
fn what_a_down_waits_for_is_said_to_stop() {
    let c = case("lr-while", ("running", &ours()), &done());
    let data = c.dir.0.join("data");
    assert_eq!(look(&data, Some(&c.cfg)).stopping, None);
    let held = crate::hold_to_stop(&data).unwrap();
    assert_eq!(look(&data, Some(&c.cfg)).stopping, Some(vec!["db".into()]));
    drop(held);
    // An uninstall has it: nothing is said of what runs.
    let held = crate::hold(&data).unwrap();
    assert_eq!(look(&data, Some(&c.cfg)), super::Left::default());
    drop(held);
}

/// A daemon was asked to stop and has not said yet what it waits for: what runs of it is not said to be stopped.
#[tokio::test]
async fn what_a_daemon_has_that_was_only_asked_to_stop_is_said_to_stop() {
    let c = case("lr-asked", ("running", &ours()), &done());
    let data = c.dir.0.join("data");
    let run = data.join("run");
    let _web = left_behind(&run, "web");
    let _runs = crate::hold(&data).unwrap();
    let me = crate::stopping::who(std::process::id()).unwrap();
    std::fs::write(run.join("doze.daemon.lock"), format!("{me}\n")).unwrap();
    assert_eq!(look(&data, Some(&c.cfg)).stopping, None);
    std::fs::write(run.join(crate::stopping::ASKED), me).unwrap();
    assert_eq!(look(&data, Some(&c.cfg)).stopping, Some(vec!["web".into()]));
}

/// What the next daemon stops of one that was killed: what needs another first, and all at once with an engine that says
/// nothing, for each then takes all of its time.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_stops_what_was_left_in_order_or_with_a_silent_engine_at_once() {
    if !doze_os::process::sweep_needed() {
        return;
    }
    let silent = json!({"on": "container.inspect", "repeat": true, "frames": []}).to_string();
    let mut answers: Vec<String> = ["db", "api", "web", "alone"].map(runs).to_vec();
    answers.push(always("container.stop", &done()));
    for (tag, lines, says, waves) in [
        ("lr-start", answers, false, vec!["1 process", "1 process"]),
        ("lr-start-slow", vec![silent], true, vec!["2 processes"]),
    ] {
        let c = with(tag, FOUR, &lines);
        let e = doze_engine::Engine::builder("t", c.dir.0.join("data"))
            .build()
            .unwrap();
        let run = e.stack().run_dir();
        assert_eq!(super::order(&run, &c.cfg), Default::default());
        assert!(c.fake.ops().is_empty(), "{tag}: asked with nothing left");

        let _left = ["db", "web"].map(|name| left_behind(&run, name));
        let (of, cfg) = (run.clone(), c.cfg.clone());
        let order = doze_os::task::apart("order", move || super::order(&of, &cfg)).await;
        let (holds, why) = order.unwrap();
        assert_eq!(why.is_some(), says, "{tag}: {why:?}");
        let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let hears = said.clone();
        let swept = e
            .reconcile(holds, move |line| hears.lock().unwrap().push(line))
            .await
            .unwrap();
        assert_eq!(swept.len(), 2, "{tag}: {swept:?}");
        let said = said.lock().unwrap();
        let began = said.iter().filter_map(|l| l.strip_prefix("stopping "));
        let began: Vec<&str> = began.map(|l| l.split(" a ").next().unwrap()).collect();
        assert_eq!(began, waves, "{tag}: {said:?}");
    }
}

/// A process with the record of a killed daemon's `name`.
fn left_behind(run: &std::path::Path, name: &str) -> doze_os::tree::Tree {
    let mut cmd = tokio::process::Command::new("sleep");
    cmd.arg("600").stdin(std::process::Stdio::null());
    let tree = doze_os::tree::Tree::spawn(cmd).unwrap();
    doze_engine::pidfile::Pids::new(run, name)
        .write_records(&[doze_engine::pidfile::Record {
            pid: tree.pid().unwrap(),
            ask: doze_os::process::Ask::Terminate,
            grace: std::time::Duration::from_secs(5),
            token: tree.token().to_owned(),
        }])
        .unwrap();
    tree
}

/// A first start that a killed daemon left at work: whoever stops it is told what that cuts, and of one that is finished nothing.
#[test]
fn a_stop_says_which_first_start_it_cuts() {
    const NAME: &str = "shop-db-data";
    for (n, (state, says)) in [("starting", true), ("not-ready", true), ("ready", false)]
        .into_iter()
        .enumerate()
    {
        let mut its = made(OURS, "shop-db", &ours());
        let c = its["ok"]["container"].as_object_mut().unwrap();
        c.insert("phase".into(), "running".into());
        c.insert("id".into(), "c1".into());
        c.insert("started_ms".into(), 5.into());
        let ready = json!({"state": state, "probe": "port 5432", "within_ms": 1000});
        c.insert("ready".into(), ready);
        let lines = [
            always("container.inspect", &its),
            always("volume.list", &volumes(&[])),
            always("container.stop", &done()),
        ];
        let hcl = "stack = \"shop\"\ncontainer \"db\" {\n  image = \"postgres:17\"\n  port = 5432\n  volume \"data\" { path = \"/data\" }\n}\n";
        let mut c = with(&format!("lrf{n}"), hcl, &lines);
        let data = c.dir.0.join("data");
        c.cfg.data_dir = data.to_string_lossy().into_owned();
        let folder = std::path::PathBuf::from(c.cfg.cluster_dir("db"));
        std::fs::create_dir_all(&folder).unwrap();
        let noted = json!({NAME: {
            "id": "v1", "settled": false, "first": "begun", "keeps": "sets-up", "run": "c1/5",
        }});
        std::fs::write(folder.join("first-start.json"), noted.to_string()).unwrap();
        let mut said = Vec::new();
        stop(&data, Some(&c.cfg), Pace::InOrder, &mut |l| said.push(l)).unwrap();
        let cut = said.iter().any(|l| crate::container::is_cut_said(l));
        assert_eq!(cut, says, "{state}: {said:?}");
    }
}
