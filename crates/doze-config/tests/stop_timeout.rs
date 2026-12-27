//! `stop_timeout`: how long an app, a service or a container gets to stop once it is asked, before it is killed. A
//! database that runs as an app writes its last on the way out, and only its owner knows how long that takes.
#![allow(clippy::unwrap_used, clippy::panic)]

mod support;

use doze_config::stack::{Wiring, to_stack};
use doze_config::{Config, Error, Options, load};
use doze_engine::stack::Kind;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use support::{Fixtures, OracleHost};

fn loaded(blocks: &str) -> Result<Config, Error> {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("doze.hcl"),
        format!("stack = \"s\"\n{blocks}"),
    )
    .unwrap();
    let host = OracleHost {
        home: d.path().join("home"),
        cwd: d.path().to_owned(),
        zone: None,
    };
    let opts = Options {
        host: &host,
        modules: &Fixtures,
        vars: BTreeMap::new(),
        version: "dev".into(),
        shares: &doze_config::NoShares,
    };
    load("doze.hcl", &opts)
}

/// What the engine is given for the command `name`.
fn given(cfg: &Config, name: &str) -> Duration {
    let w = Wiring {
        planner: &|_| -> Arc<dyn doze_engine::Planner> { panic!("no module") },
        outside: &|_| None,
        extra_env: BTreeMap::new(),
        fetch: None,
    };
    let stack = to_stack(cfg, &w);
    match &stack.service(name).unwrap().kind {
        Kind::Process(p) => p.stop_timeout,
        _ => panic!("{name} is no command"),
    }
}

#[test]
fn a_command_gets_what_its_block_says_or_ten_seconds() {
    let cfg = loaded(
        r#"
app "plain" { run = "x" }
app "slow" {
  run          = "x"
  stop_timeout = "45s"
}
service "db" {
  run          = "x"
  stop_timeout = "2m"
}
"#,
    )
    .unwrap();
    let s = Duration::from_secs;
    let all = ["plain", "slow", "db"].map(|n| given(&cfg, n));
    assert_eq!(all, [s(10), s(45), s(120)]);
}

#[test]
fn a_container_has_it_too_and_its_images_own_without() {
    let cfg = loaded(
        "container \"a\" {\n  image = \"m:1\"\n  stop_timeout = \"30s\"\n}\ncontainer \"b\" { image = \"m:1\" }\n",
    )
    .unwrap();
    let of = |n: &str| cfg.instance(n).unwrap().container().unwrap().stop_timeout;
    assert_eq!(of("a"), Some(Duration::from_secs(30)));
    assert_eq!(of("b"), None);
}

/// What `doze lint` and every load says of one that is no time, or more than a shutdown would wait.
#[test]
fn what_is_no_time_or_too_long_is_refused() {
    for block in [
        "app \"a\" {\n  run = \"x\"",
        "service \"a\" {\n  run = \"x\"",
        "container \"a\" {\n  image = \"m:1\"",
    ] {
        for bad in ["0s", "-1s", "soon", "121s", "1h"] {
            let why = loaded(&format!("{block}\n  stop_timeout = \"{bad}\"\n}}\n"));
            let why = why.err().unwrap().to_string();
            assert!(
                why.contains(&format!("stop_timeout = \"{bad}\"")) && why.contains("\"2m\""),
                "{block} {bad}: {why}"
            );
        }
    }
}
