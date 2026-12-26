//! What is asked of the engine for a container's figures, and how often, against the scripted engine.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;
use crate::container::engine::Prepared;
use doze_containers_client::fake::FakeEngine;
use serde_json::json;
use std::path::PathBuf;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(d: &Path) -> doze_config::Config {
    let env = BTreeMap::from([(
        "DOZE_HOME".to_owned(),
        d.join("h").to_string_lossy().into_owned(),
    )]);
    let path = d.join("doze.hcl").to_string_lossy().into_owned();
    let src = "stack = \"shop\"\ncontainer \"db\" {\n  image = \"db:1\"\n}\n";
    crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(src, &path, o, false)
    })
    .unwrap()
}

/// A stack of one container the engine has made as `5ea7`, and an engine that answers with `samples` in turn.
fn stack(tag: &str, samples: &[(u64, u64)]) -> (Dir, FakeEngine, Vec<Arc<ContainerPlanner>>) {
    let d = std::env::temp_dir().join(format!("dzu-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let cfg = config(&d);
    let p = ContainerPlanner::new(&cfg, cfg.instance("db").unwrap(), "doze".into()).unwrap();
    *crate::lock(&p.ready) = Some(Prepared {
        id: "5ea7".into(),
        private: crate::container::request::Private::default(),
    });
    let mut script = vec![json!({"hello": {"proto": 1, "version": "0.1.0"}}).to_string()];
    for (memory, cpu) in samples {
        let one = json!({"id": "5ea7", "memory_bytes": memory, "cpu_usec": cpu, "pids": 3});
        script.push(
            json!({"on": "stats", "frames": [{"ok": {"done": {}}},
                {"event": {"seq": 1, "at_ms": 1, "event": "stats", "containers": [one]}}, {"end": {}}]})
            .to_string(),
        );
    }
    let run = p.socket.parent().unwrap().to_owned();
    let fake = FakeEngine::start(&run, &script.join("\n")).unwrap();
    (Dir(d), fake, vec![Arc::new(p)])
}

/// How often it was asked for a sample (each is ended with a `cancel` once it has come).
fn asked(fake: &FakeEngine) -> usize {
    fake.ops().iter().filter(|op| *op == "stats").count()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_figures_are_the_containers_and_the_last_answer_is_given_at_once() {
    let (_d, fake, awake) = stack("own", &[(90 << 20, 0), (120 << 20, 5_000_000)]);
    let m = Arc::new(Meters::default());
    let got = m.of(&awake).await;
    assert_eq!(got["db"].memory_bytes, 90 << 20);
    // Asked again at once: the same answer, and nothing more asked of the engine.
    assert_eq!(m.of(&awake).await, got);
    assert_eq!(asked(&fake), 1);
    tokio::time::sleep(AGAIN + Duration::from_millis(50)).await;
    // The last answer still, while a new one is had for the next to ask.
    assert_eq!(m.of(&awake).await["db"].memory_bytes, 90 << 20);
    for _ in 0..200 {
        if asked(&fake) == 2 && !m.asking.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let next = m.of(&awake).await["db"];
    assert_eq!(next.memory_bytes, 120 << 20);
    assert!(next.cpu > 0.0, "{next:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn with_no_container_awake_or_no_engine_nothing_is_asked_or_said() {
    let (_d, fake, awake) = stack("none", &[]);
    let m = Arc::new(Meters::default());
    assert!(m.of(&[]).await.is_empty());
    assert!(fake.ops().is_empty());
    drop(fake);
    assert!(m.of(&awake).await.is_empty());
}

/// What a status says of a container is the engine's figure, never that of the process the daemon runs for it (here
/// this very program), and that process is not listed under it.
#[tokio::test(flavor = "multi_thread")]
async fn a_status_has_the_containers_memory_and_not_its_helpers() {
    let (d, fake, all) = stack("status", &[(90 << 20, 0)]);
    let planner = |_: &doze_config::Instance| -> Arc<dyn doze_engine::Planner> { all[0].clone() };
    let wiring = doze_config::stack::Wiring {
        planner: &planner,
        extra_env: BTreeMap::new(),
        fetch: None,
        outside: &|_| None,
    };
    let engine = doze_engine::Engine::new(doze_config::stack::to_stack(&config(&d.0), &wiring));
    let info = crate::StackInfo::default();
    let labels = BTreeMap::from([(
        "db".to_owned(),
        crate::Labels {
            kind: "container".into(),
            ..crate::Labels::default()
        },
    )]);
    let daemon = crate::Daemon::at(engine.unwrap(), labels, info, d.0.join("d.sock"))
        .with_containers(crate::container::Containers::new(all.clone()));
    let view = || doze_control::InstanceView {
        name: "db".into(),
        pid: std::process::id().into(),
        ..Default::default()
    };
    let mut views = vec![view()];
    crate::meters::fill(&daemon, &mut views).await;
    assert_eq!(views[0].ram, 90 << 20);
    assert!(views[0].children.is_empty(), "{:?}", views[0].children);
    // The engine is gone: no figure, rather than the helper's.
    drop(fake);
    tokio::time::sleep(AGAIN).await;
    *crate::lock(&daemon.inner.usage.last) = None;
    let mut views = vec![view()];
    crate::meters::fill(&daemon, &mut views).await;
    assert_eq!((views[0].ram, views[0].children.len()), (0, 0));
}

#[test]
fn cpu_is_the_time_used_between_two_readings() {
    let raw = |cpu| {
        let s = Sampled {
            memory_bytes: 1,
            cpu_usec: cpu,
        };
        BTreeMap::from([("a".to_owned(), s)])
    };
    let t = Instant::now();
    let first = Reading::after(None, raw(9_000_000), t);
    assert_eq!(first.used["a"].cpu, 0.0);
    let at = |s| t + Duration::from_secs(s);
    let second = Reading::after(Some(&first), raw(10_000_000), at(2));
    assert!((second.used["a"].cpu - 50.0).abs() < 0.01);
    // Started again: its count is from its own start.
    let again = Reading::after(Some(&second), raw(5), at(4));
    assert_eq!(again.used["a"].cpu, 0.0);
}

/// An engine whose VM is asleep keeps the stream open and says nothing on it.
#[test]
fn an_engine_that_has_no_sample_to_give_holds_nobody() {
    let d = Dir(std::env::temp_dir().join(format!("dzu-silent-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&d.0);
    std::fs::create_dir_all(&d.0).unwrap();
    let socket = d.0.join("engine.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let engine = std::thread::spawn(move || {
        use std::io::{BufRead, Write};
        let (mut to, _) = listener.accept().unwrap();
        let mut from = std::io::BufReader::new(to.try_clone().unwrap());
        let mut line = String::new();
        from.read_line(&mut line).unwrap();
        to.write_all(b"{\"hello\": {\"proto\": 1, \"version\": \"0.1.0\"}}\n")
            .unwrap();
        // Until the other side is gone.
        while from.read_line(&mut line).is_ok_and(|n| n > 0) {}
    });
    let began = Instant::now();
    assert_eq!(crate::container::engine::usage(&socket), None);
    assert!(began.elapsed() < Duration::from_secs(10));
    engine.join().unwrap();
}
