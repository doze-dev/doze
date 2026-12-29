//! The containers engine before the machine powers off, against the scripted engine: nothing of a person's is stopped for
//! good, and an engine that does not run is not started.
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use doze_containers_client::fake::FakeEngine;
use doze_desk::act::Cli;
use doze_desk::containers::fixtures::day;
use doze_desk::power_off::{Machine, Part, Real};
use doze_desk::{EngineSource, Hub, Options, StackKey};
use serde_json::{Value, json};

fn line(on: &str, frames: Value) -> String {
    json!({"on": on, "frames": frames, "repeat": true}).to_string()
}

#[test]
fn the_engine_sleeps_after_the_containers_that_no_stack_owns() {
    let run = std::env::temp_dir().join(format!("dzp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&run);
    let state = day();
    let containers: Vec<_> = state.containers.iter().map(|c| &c.view).collect();
    let slept = json!([{"ok": {"container": containers.first().unwrap()}}]);
    let script = [
        json!({"hello": {"proto": 1, "version": "0.1.2"}}).to_string(),
        line(
            "container.list",
            json!([{"ok": {"containers": containers}}]),
        ),
        line("container.sleep", slept),
        line("engine.stop", json!([{"ok": {"engine": state.engine}}])),
    ]
    .join("\n");
    let engine = FakeEngine::start(&run, &script).unwrap();
    let mut o = Options::new(run.join("home"));
    o.engine = EngineSource::Socket(engine.socket().to_owned());
    let real = Real::new(Hub::start(o), None);
    assert!(!real.ended(&Part::Engine));
    real.ask(&Part::Engine);
    let from = Instant::now();
    while !real.ended(&Part::Engine) {
        assert!(from.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
    }
    let seen: Vec<Value> = engine
        .seen()
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let op = |v: &Value, op: &str| v.get("op").and_then(Value::as_str) == Some(op);
    let mut slept: Vec<&str> = seen
        .iter()
        .filter(|v| op(v, "container.sleep"))
        .filter_map(|v| v.pointer("/container")?.as_str())
        .collect();
    slept.sort_unstable();
    let mut own: Vec<&str> = state
        .containers
        .iter()
        .filter(|c| c.stack.is_none() && doze_containers_view::container::is_awake(c))
        .map(|c| c.name.as_str())
        .collect();
    own.sort_unstable();
    assert!(!own.is_empty() && state.containers.iter().any(|c| c.stack.is_some()));
    assert_eq!(slept, own, "a stack's containers are its daemon's to stop");
    let last = seen
        .iter()
        .rfind(|v| op(v, "container.sleep") || op(v, "engine.stop"));
    let stop = last.filter(|v| op(v, "engine.stop")).unwrap();
    assert_ne!(stop.get("force"), Some(&json!(true)));

    // One that does not run is over at once, and stays as it is.
    drop(engine);
    let mut o = Options::new(run.join("home"));
    o.engine = EngineSource::Socket(run.join("engine.sock"));
    let real = Real::new(Hub::start(o), None);
    // A program that the other test starts at this instant has the engine's lock too, until it runs.
    let from = Instant::now();
    while !real.ended(&Part::Engine) {
        assert!(from.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = std::fs::remove_dir_all(&run);
}

/// A stack that still boots: it has no socket yet, and the `doze up` that starts it holds what `doze down` waits for.
#[test]
fn one_that_still_boots_is_asked_itself() {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::process::CommandExt as _;
    let dir = std::env::temp_dir().join(format!("dzpb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let project = dir.join("shop");
    std::fs::create_dir_all(&project).unwrap();
    let config = project.join("doze.hcl");
    std::fs::write(&config, "").unwrap();
    let key = StackKey::for_config(&dir.join("home"), &config);
    std::fs::create_dir_all(key.run_dir()).unwrap();
    doze_projects::update(key.dir(), |p| {
        p.config = config.to_string_lossy().into_owned()
    })
    .unwrap();
    let waits = dir.join("doze");
    let asked = dir.join("asked");
    let script = format!(
        "#!/bin/sh\necho \"$@\" > {}\nexec sleep 8\n",
        asked.display()
    );
    std::fs::write(&waits, script).unwrap();
    std::fs::set_permissions(&waits, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut daemon = std::process::Command::new("sleep")
        .arg("60")
        .process_group(0)
        .spawn()
        .unwrap();
    let mut lock = std::fs::File::create(key.run_dir().join("doze.daemon.lock")).unwrap();
    lock.lock().unwrap();
    let pid = daemon.id();
    write!(lock, "{pid} {}", doze_os::identity::mark(pid).unwrap()).unwrap();
    let mut o = Options::new(dir.join("home"));
    o.engine = EngineSource::Socket(dir.join("engine.sock"));
    let cli = Cli {
        program: waits,
        home: dir.join("home"),
    };
    let real = Real::new(Hub::start(o), Some(cli));
    let stacks = real.stacks().unwrap();
    assert_eq!(stacks.iter().map(|s| &s.key).collect::<Vec<_>>(), [&key]);
    let began = Instant::now();
    stacks.into_iter().for_each(|s| real.ask(&Part::Stack(s)));
    daemon.wait().unwrap();
    let took = began.elapsed();
    drop(lock);
    // It says for what, so that the stack comes back after the restart.
    let asked = std::fs::read_to_string(asked).unwrap();
    let of = config.display();
    assert_eq!(
        asked.trim(),
        format!("--json -y down --for-shutdown -c {of}")
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        took > Duration::from_secs(2) && took < Duration::from_secs(7),
        "{took:?}"
    );
}
