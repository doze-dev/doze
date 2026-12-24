//! What a stack's `defaults` reach: the log limits go to the engine's log store, and a container takes `env` and
//! `ready_timeout` from them as an app does. A stack-wide `listen` stays refused.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;

use doze_config::stack::{Wiring, to_stack};
use doze_config::{Config, Error, Options, load};
use doze_engine::stack::Planner;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use support::{Fixtures, OracleHost};

/// A throwaway project and home, removed when dropped.
struct Project(PathBuf);

impl Project {
    fn new(name: &str, source: &str) -> Project {
        let root = std::env::temp_dir().join(format!(
            "doze-config-defaults-{}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(root.join("stack")).unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();
        std::fs::write(root.join("stack/doze.hcl"), source).unwrap();
        Project(root)
    }

    fn load(&self) -> Result<Config, Error> {
        let host = OracleHost {
            home: self.0.join("home"),
            cwd: self.0.join("stack"),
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
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn loaded(name: &str, source: &str) -> Config {
    let p = Project::new(name, source);
    p.load().unwrap()
}

#[test]
fn log_runs_and_log_size_reach_the_engines_log_store() {
    let cfg = loaded(
        "logs",
        "stack = \"s\"\ndefaults {\n  log_runs = 3\n  log_size = \"2MB\"\n}\napp \"a\" {\n  run = \"a\"\n}\n",
    );
    // The only block is an app, which the engine plans itself: no module planner is asked.
    let planner = |_: &doze_config::model::Instance| -> Arc<dyn Planner> { panic!("no module") };
    let w = Wiring {
        planner: &planner,
        outside: &|_| None,
        extra_env: BTreeMap::new(),
        fetch: None,
    };
    let stack = to_stack(&cfg, &w);
    assert_eq!(stack.log_limits.max_runs, 3);
    assert_eq!(stack.log_limits.max_bytes, 2 << 20);
}

#[test]
fn log_limits_left_out_are_the_stores_own_defaults() {
    let cfg = loaded(
        "logs-default",
        "stack = \"s\"\napp \"a\" {\n  run = \"a\"\n}\n",
    );
    let planner = |_: &doze_config::model::Instance| -> Arc<dyn Planner> { panic!("no module") };
    let w = Wiring {
        planner: &planner,
        outside: &|_| None,
        extra_env: BTreeMap::new(),
        fetch: None,
    };
    let stack = to_stack(&cfg, &w);
    assert_eq!(stack.log_limits, doze_logstore::Options::default());
}

const WITH_DEFAULTS: &str = r#"
stack = "s"
defaults {
  ready_timeout = "45s"
  env           = { SHARED = "from-defaults", LEVEL = "debug" }
}
container "own" {
  image         = "m:1"
  ready_timeout = "10s"
  env           = { LEVEL = "trace" }
}
container "plain" {
  image = "m:1"
}
app "api" {
  run = "api"
}
"#;

#[test]
fn a_container_takes_env_and_ready_timeout_from_defaults() {
    let cfg = loaded("container", WITH_DEFAULTS);
    let plain = cfg.instance("plain").and_then(|i| i.container()).unwrap();
    assert_eq!(plain.ready_timeout, Some(Duration::from_secs(45)));
    assert_eq!(plain.env["SHARED"], "from-defaults");
    assert_eq!(plain.env["LEVEL"], "debug");
}

#[test]
fn a_containers_own_values_win_over_defaults() {
    let cfg = loaded("container-own", WITH_DEFAULTS);
    let own = cfg.instance("own").and_then(|i| i.container()).unwrap();
    assert_eq!(own.ready_timeout, Some(Duration::from_secs(10)));
    assert_eq!(own.env["LEVEL"], "trace", "the block wins, key by key");
    assert_eq!(own.env["SHARED"], "from-defaults", "the rest merges in");
}

#[test]
fn an_app_still_takes_the_same_defaults() {
    let cfg = loaded("app", WITH_DEFAULTS);
    let api = cfg.instance("api").and_then(|i| i.command()).unwrap();
    assert_eq!(api.ready_timeout, Duration::from_secs(45));
    assert_eq!(api.env["SHARED"], "from-defaults");
}

#[test]
fn a_stack_wide_listen_is_still_refused_with_its_message() {
    let p = Project::new("listen", "stack = \"s\"\nlisten = \"127.0.0.1:1\"\n");
    let e = p.load().unwrap_err();
    let d = e.diags.iter().next().unwrap();
    assert_eq!(
        d.summary,
        "a stack-wide `listen` is gone: doze never gave instances ports from it"
    );
}
