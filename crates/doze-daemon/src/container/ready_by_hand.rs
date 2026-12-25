//! The stack's engine and a real containers engine together: a block is woken through its planner and `doze __container`,
//! and asked for a query the moment the wake answers. Run by hand against a throwaway engine, never one in use:
//!
//! ```sh
//! doze-containerd --data $D/data --run $D/run --assets $SET --no-names --idle-exit-secs never &
//! cargo build -p doze-cli
//! DOZE_READY_SOCKET=$D/run/engine.sock DOZE_READY_DOZE=target/debug/doze \
//!   cargo test -p doze-daemon ready_by_hand -- --ignored --nocapture
//! ```
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use super::ContainerPlanner;
use super::truth_run::follow;
use doze_engine::events::Cause;
use doze_engine::{Engine, Service};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The block `name` of `src`, on the engine at `socket`.
fn planner(dir: &Path, name: &str, src: &str) -> ContainerPlanner {
    let env = BTreeMap::from([(
        "DOZE_HOME".to_owned(),
        dir.join("home").to_string_lossy().into_owned(),
    )]);
    let path = dir.join("doze.hcl").to_string_lossy().into_owned();
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(src, &path, o, false)
    })
    .unwrap();
    let i = cfg.instance(name).unwrap().clone();
    let doze = PathBuf::from(std::env::var("DOZE_READY_DOZE").unwrap());
    ContainerPlanner {
        socket: std::env::var("DOZE_READY_SOCKET").unwrap().into(),
        ..ContainerPlanner::new(&cfg, &i, doze.canonicalize().unwrap()).unwrap()
    }
}

/// Postgres's answer to a startup packet: `R` (come in) or its refusal.
fn postgres_answers(at: &str) -> Result<(), String> {
    let mut c = std::net::TcpStream::connect(at).map_err(|e| e.to_string())?;
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let body = b"\x00\x03\x00\x00user\0postgres\0\0";
    let len = u32::try_from(body.len() + 4).unwrap().to_be_bytes();
    c.write_all(&[&len[..], &body[..]].concat())
        .map_err(|e| e.to_string())?;
    let mut said = [0u8; 256];
    let n = c.read(&mut said).map_err(|e| e.to_string())?;
    match said.first() {
        Some(b'R') if n > 0 => Ok(()),
        _ => Err(String::from_utf8_lossy(said.get(..n).unwrap()).into_owned()),
    }
}

/// The first value of the first row Postgres answers `sql` with.
fn asked(at: &str, sql: &str) -> Result<String, String> {
    let mut c = std::net::TcpStream::connect(at).map_err(|e| e.to_string())?;
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let body = b"\x00\x03\x00\x00user\0postgres\0\0";
    let framed = |body: &[u8]| {
        let len = u32::try_from(body.len() + 4).unwrap().to_be_bytes();
        [&len[..], body].concat()
    };
    c.write_all(&framed(body)).map_err(|e| e.to_string())?;
    let query = [b"Q", &framed(&[sql.as_bytes(), b"\0"].concat())[..]].concat();
    let mut sent = false;
    loop {
        let mut head = [0u8; 5];
        c.read_exact(&mut head).map_err(|e| e.to_string())?;
        let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]);
        let mut said = vec![0u8; usize::try_from(len).unwrap() - 4];
        c.read_exact(&mut said).map_err(|e| e.to_string())?;
        match head[0] {
            b'E' => return Err(String::from_utf8_lossy(&said).into_owned()),
            b'Z' if !sent => {
                sent = true;
                c.write_all(&query).map_err(|e| e.to_string())?;
            }
            // A count of columns, then a length and a value for each.
            b'D' => return Ok(String::from_utf8_lossy(said.get(6..).unwrap()).into_owned()),
            _ => {}
        }
    }
}

/// Seven files, each at work for 12 s (rows of no account, with an index) before its 100 rows that count.
fn write_busy_seed(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let tables = "create table seeded (n int);\ncreate table filler (t text);\ncreate index on filler (t);\n";
    std::fs::write(dir.join("00.sql"), tables).unwrap();
    for i in 1..=7 {
        let sql = format!(
            "do $$ declare began timestamptz := clock_timestamp(); begin\n  while clock_timestamp() - began < '12 s' loop\n    insert into filler select md5(random()::text) from generate_series(1, 2000);\n  end loop;\nend $$;\ninsert into seeded select generate_series(1, 100) + {i} * 1000;\n"
        );
        std::fs::write(dir.join(format!("{i:02}.sql")), sql).unwrap();
    }
}

/// Ten files of 100 rows each, 4 s apart, which a first start of Postgres runs.
fn write_seed(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("00.sql"), "create table seeded (n int);\n").unwrap();
    for i in 1..=10 {
        let sql = format!(
            "select pg_sleep(4);\ninsert into seeded select generate_series(1, 100) + {i} * 1000;\n"
        );
        std::fs::write(dir.join(format!("{i:02}.sql")), sql).unwrap();
    }
}

/// A Postgres with a long seed, and a Valkey probed on a port it never opens.
const SEED_AND_NEVER: &str = "stack = \"proof\"\ncontainer \"seed\" {\n  image = \"postgres:17\"\n  port = 5432\n  env = { POSTGRES_HOST_AUTH_METHOD = \"trust\" }\n  mount {\n    source = \"seed\"\n    path = \"/docker-entrypoint-initdb.d\"\n    read_only = true\n  }\n  ready_timeout = \"5s\"\n}\ncontainer \"never\" {\n  image = \"valkey/valkey:8\"\n  port = 9999\n  ready_timeout = \"5s\"\n}\n";

/// How long until `p`'s container is asleep: half a minute at the most.
async fn asleep_in(p: &ContainerPlanner) -> Duration {
    let from = Instant::now();
    while p.seen() != super::Seen::Asleep {
        assert!(from.elapsed() < Duration::from_secs(30), "{:?}", p.seen());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    from.elapsed()
}

/// A first start that is still at work when its hour is over is not cut off by the stack's idle rule, says that it is
/// kept awake for it, and has all of its data; one that does nothing and is never ready sleeps once the hour is over.
/// The engine is a debug build with an hour of 40 s: `DOZE_TEST_SETTING_UP_MS=40000 doze-containerd …`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine with a short hour: see the comment"]
async fn a_first_start_at_work_past_the_hour_is_not_cut_off() {
    let dir = std::env::temp_dir().join(format!("dzrh-hour-{}", std::process::id()));
    write_busy_seed(&dir.join("seed"));
    let [seed, never] = ["seed", "never"].map(|n| Arc::new(planner(&dir, n, SEED_AND_NEVER)));
    let mut b = Engine::builder("proof", dir.join("data")).idle_timeout(Duration::from_secs(2));
    for (n, p) in [("seed", &seed), ("never", &never)] {
        b = b.service(Service::planned(n, p.clone()));
    }
    let e = b.build().unwrap();
    let all = [seed.clone(), never.clone()];
    let (follower, _reaper) = (
        follow(&e, &super::Containers::new(all.to_vec())),
        e.background(),
    );
    let t = Instant::now();
    let (a, b) = tokio::join!(
        e.wake("seed", Cause::Connection),
        e.wake("never", Cause::Connection)
    );
    assert!(a.is_err() && b.is_err(), "both are late");
    let mut kept = None;
    let mut told = String::new();
    let at = loop {
        let i = e.get("seed").unwrap();
        assert!(
            i.state.running(),
            "cut off at {:?}: {}",
            t.elapsed(),
            i.last_error
        );
        if i.last_error.is_empty() {
            break i.backend;
        }
        let said = seed.said();
        let late = said
            .late
            .map(|l| format!("{} (setting up: {})", l.why, l.setting_up));
        if late.as_ref().is_some_and(|l| *l != told) {
            told = late.unwrap();
            println!("seed at {:?}: {told}", t.elapsed());
        }
        if kept.is_none() && i.last_error.contains("so it is kept awake") {
            kept = Some(t.elapsed());
        }
        assert!(t.elapsed() < Duration::from_secs(300), "{told}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    println!("ready after all, at {:?}", t.elapsed());
    println!("kept for its work from {kept:?}");
    let count = tokio::task::spawn_blocking(move || asked(&at, "select count(*) from seeded"));
    let rows = count.await.unwrap().unwrap();
    println!("{rows} rows of 700");
    assert_eq!(rows, "700");
    assert!(
        kept.is_some_and(|k| k > Duration::from_secs(40)),
        "{kept:?}"
    );
    // Ready, it sleeps by the stack's rule.
    println!("asleep {:?} after it was ready", asleep_in(&seed).await);
    // Quiet is said at the second look after the hour, half a minute on: the seed may be ready before that.
    asleep_in(&never).await;
    let slept = t.elapsed();
    println!("never, which does nothing, asleep by {slept:?}");
    assert!(slept > Duration::from_secs(40), "{slept:?}");
    e.shutdown().await;
    drop(follower);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A first start that takes five times its bound: it goes on, although it is idle all the while and the stack puts
/// idle instances to sleep after 2 s, and all of its data is there, then and after a sleep. Its `ready` is then edited:
/// the same container, judged the new way. It names no volume for its data, so one made again would have none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn a_first_start_past_its_bound_keeps_all_its_data() {
    const ROWS: &str = "select count(*) from seeded";
    let dir = std::env::temp_dir().join(format!("dzrh-seed-{}", std::process::id()));
    write_seed(&dir.join("seed"));
    let src = |ready: &str| {
        format!(
            "stack = \"proof\"\ncontainer \"seed\" {{\n  image = \"postgres:17\"\n  port = 5432\n  env = {{ POSTGRES_HOST_AUTH_METHOD = \"trust\" }}\n  mount {{\n    source = \"seed\"\n    path = \"/docker-entrypoint-initdb.d\"\n    read_only = true\n  }}\n{ready}}}\n"
        )
    };
    let run = |ready: &str| {
        let p = Arc::new(planner(&dir, "seed", &src(ready)));
        let b = Engine::builder("proof", dir.join("data")).idle_timeout(Duration::from_secs(2));
        let e = b.service(Service::planned("seed", p.clone())).build();
        (e.unwrap(), p)
    };
    let (e, p) = run("  ready_timeout = \"8s\"\n");
    let (follower, _reaper) = (
        follow(&e, &super::Containers::new(vec![p.clone()])),
        e.background(),
    );
    let t = Instant::now();
    let why = e.wake("seed", Cause::Connection).await.unwrap_err();
    let first = why.to_string().lines().next().unwrap().to_owned();
    println!("late after {:?}: {first}", t.elapsed());
    assert!(t.elapsed() < Duration::from_secs(20));
    let at = loop {
        let i = e.get("seed").unwrap();
        assert!(i.state.running(), "{:?}: {}", i.state, i.last_error);
        if i.last_error.is_empty() {
            break i.backend;
        }
        assert!(t.elapsed() < Duration::from_secs(180), "{:?}", p.seen());
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    println!("ready after all, at {:?}: {:?}", t.elapsed(), p.seen());
    let rows = |at: String| async {
        let ask = move || asked(&at, ROWS);
        tokio::task::spawn_blocking(ask).await.unwrap().unwrap()
    };
    assert_eq!(rows(at).await, "1000");
    let asleep = Instant::now();
    while p.seen() != super::Seen::Asleep {
        assert!(asleep.elapsed() < Duration::from_secs(30), "{:?}", p.seen());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("asleep {:?} after that", asleep.elapsed());
    let made = p.prepare().unwrap().id;
    // The first daemon ends, and its follower with it: left to run, it would put to sleep what the next one wakes.
    e.shutdown().await;
    follower.abort();

    let (e, p) = run("  ready = exec(\"pg_isready -h 127.0.0.1\")\n");
    let _follower = follow(&e, &super::Containers::new(vec![p.clone()]));
    let at = e.wake("seed", Cause::Connection).await.unwrap().backend;
    assert_eq!(rows(at).await, "1000", "after a sleep");
    assert_eq!(
        p.prepare().unwrap().id,
        made,
        "not made again for its `ready`"
    );
    let mut c = super::engine::connect(&p.socket).unwrap();
    let v = super::engine::inspect(&mut c, &p.want.container).unwrap();
    let ready = v.unwrap().ready.unwrap();
    println!(
        "then judged by {} within {} ms",
        ready.probe, ready.within_ms
    );
    assert!(ready.probe.contains("pg_isready"));
    assert_eq!(ready.within_ms, 120_000, "the engine's own again");
    e.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// A block that is never ready and has 20 s to be, and one that is at once.
fn slow_and_quick(dir: &Path) -> [Arc<ContainerPlanner>; 2] {
    let slow = "  ready = exec(\"false\")\n  ready_timeout = \"20s\"\n";
    [("slow", slow), ("quick", "")].map(|(name, ready)| {
        let src = format!(
            "stack = \"proof\"\ncontainer \"{name}\" {{\n  image = \"valkey/valkey:8\"\n  port = 6379\n{ready}}}\n"
        );
        Arc::new(planner(dir, name, &src))
    })
}

/// One container whose adoption lasts to its bound, and another that starts and goes to sleep meanwhile: the stack says
/// each of the other's within a moment, and the slow one is left to run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn a_slow_container_freezes_no_other() {
    use super::Seen;
    use doze_containers_proto::control::Op;
    use doze_engine::State;
    let dir = std::env::temp_dir().join(format!("dzrh-two-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let all = slow_and_quick(&dir);
    let mut b = Engine::builder("proof", &dir);
    for p in &all {
        p.prepare().unwrap();
        b = b.service(Service::planned(&p.want.block, p.clone()));
    }
    let e = b.build().unwrap();
    let _follower = follow(&e, &super::Containers::new(all.to_vec()));
    // Someone else starts them and puts one to sleep: the stack only hears of it.
    let ask = |p: &ContainerPlanner, op: fn(String) -> Op| {
        let mut c = super::engine::connect(&p.socket).unwrap();
        c.call(op(p.want.container.clone())).unwrap();
    };
    let start = |container| Op::ContainerStart { container };
    let sleep = |container| Op::ContainerSleep {
        container,
        if_unused: false,
    };
    let state = |name: &str| e.get(name).unwrap().state;
    let [slow, quick] = &all;
    let begun = Instant::now();
    ask(slow, start);
    while state("slow") != State::Booting {
        assert!(begun.elapsed() < Duration::from_secs(10), "taken up");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    for round in 0..3 {
        for (op, seen) in [
            (start as fn(String) -> Op, Seen::Awake),
            (sleep, Seen::Asleep),
        ] {
            ask(quick, op);
            let t = Instant::now();
            while quick.seen() != seen || state("quick").running() != (seen == Seen::Awake) {
                assert!(t.elapsed() < Duration::from_secs(3), "{seen:?} is not said");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            println!(
                "quick {round}: {seen:?} said {:?} after it was",
                t.elapsed()
            );
        }
    }
    println!(
        "the slow one meanwhile: {:?}, {:?}",
        slow.seen(),
        state("slow")
    );
    assert_eq!(
        (slow.seen(), state("slow")),
        (Seen::Starting, State::Booting)
    );
    while slow.seen() != Seen::Late || !state("slow").running() {
        assert!(
            begun.elapsed() < Duration::from_secs(40),
            "late and running"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let why = e.get("slow").unwrap().last_error;
    println!(
        "the slow one after {:?}: late, runs on: {why}",
        begun.elapsed()
    );
    e.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn a_wake_answers_when_the_program_does() {
    let dir = std::env::temp_dir().join(format!("dzrh-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pg = |name: &str, ready: &str| {
        format!(
            "stack = \"proof\"\ncontainer \"{name}\" {{\n  image = \"postgres:17\"\n  port = 5432\n  env = {{ POSTGRES_HOST_AUTH_METHOD = \"trust\" }}\n{ready}}}\n"
        )
    };
    let exec = "  ready = exec(\"pg_isready -h 127.0.0.1\")\n";
    let never = "  ready = exec(\"false\")\n  ready_timeout = \"3s\"\n";
    let blocks = [
        ("plain", pg("plain", "")),
        ("exec", pg("exec", exec)),
        ("never", pg("never", never)),
    ];
    let all: Vec<Arc<ContainerPlanner>> = blocks
        .iter()
        .map(|(n, src)| Arc::new(planner(&dir, n, src)))
        .collect();
    let mut b = Engine::builder("proof", &dir);
    for p in &all {
        b = b.service(Service::planned(&p.want.block, p.clone()));
    }
    let e = b.build().unwrap();
    let _follower = follow(&e, &super::Containers::new(all.to_vec()));
    for name in ["plain", "exec"] {
        for round in 0..5 {
            let t = Instant::now();
            let at = e.wake(name, Cause::Connection).await.unwrap().backend;
            let ready = t.elapsed();
            let got = tokio::task::spawn_blocking(move || postgres_answers(&at))
                .await
                .unwrap();
            println!("{name} {round}: awake after {ready:?}, a query then: {got:?}");
            assert!(got.is_ok() || name == "plain", "{got:?}");
            e.stop(name, Cause::None).await.unwrap();
        }
    }
    let t = Instant::now();
    let why = e.wake("never", Cause::Connection).await.unwrap_err();
    let first = why.to_string().lines().next().unwrap().to_owned();
    println!("never: {first} after {:?}", t.elapsed());
    assert!(first.contains("not ready within 3 s"), "{first}");
    e.shutdown().await;
    for p in &all {
        println!(
            "{}: {:?}",
            p.want.block,
            super::engine::look(&p.socket, &p.want.container).map(|h| h.seen)
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
