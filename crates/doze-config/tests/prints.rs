//! What a running daemon compares with doze.hcl to know whether it runs the file as it is now: each block's print and
//! each stack-wide setting's. Everything the daemon runs with is in one of them, so that an edit is never taken for no
//! edit; a block's `url` has a print of its own, as an edit to it alone needs no restart.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;

use doze_config::{Config, Options, load_shape};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use support::{Fixtures, OracleHost};

const BASE: &str = r#"stack = "s"
defaults {
  names = true
}
module postgres "pg" {
  version = 16
}
app "web" {
  run  = "x"
  port = 8080
}
service "cache" {
  run  = "x"
  port = 6379
}
task "seed" {
  run = "x"
}
container "db" {
  image = "a"
  port  = 5432
  url   = "postgres://$HOST:$PORT/shop"
}
"#;

struct Stack(PathBuf);

impl Stack {
    fn new(name: &str) -> Stack {
        let root =
            std::env::temp_dir().join(format!("doze-config-prints-{}-{name}", std::process::id()));
        std::fs::create_dir_all(root.join("stack")).unwrap();
        Stack(root)
    }

    /// The file read as the daemon and `doze up` read it to compare.
    fn shape(&self, source: &str) -> Config {
        self.shape_in(&self.0.join("stack"), source)
    }

    fn shape_in(&self, dir: &Path, source: &str) -> Config {
        std::fs::write(dir.join("doze.hcl"), source).unwrap();
        let host = OracleHost {
            home: self.0.join("home"),
            cwd: dir.to_path_buf(),
            zone: None,
        };
        let opts = Options {
            host: &host,
            modules: &Fixtures,
            vars: BTreeMap::new(),
            version: "dev".into(),
            shares: &doze_config::NoShares,
        };
        load_shape("doze.hcl", &opts).unwrap_or_else(|e| panic!("{source}\n{e:?}"))
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `BASE` with `line` first in the block that starts with `header`.
fn with(header: &str, line: &str) -> String {
    assert!(BASE.contains(header), "{header}");
    BASE.replacen(header, &format!("{header}\n  {line}"), 1)
}

const PG: &str = "module postgres \"pg\" {";
const WEB: &str = "app \"web\" {";
const CACHE: &str = "service \"cache\" {";
const SEED: &str = "task \"seed\" {";
const DB: &str = "container \"db\" {";
const DEFAULTS: &str = "defaults {";

/// One edit for each thing a block says beside its `url`: its print differs, and no other block's does.
#[test]
fn an_edit_to_anything_a_block_runs_with_changes_its_print() {
    let s = Stack::new("blocks");
    let then = s.shape(BASE).block_fingerprints();
    for (name, now) in [
        ("web", with(WEB, "protocol = \"udp\"")),
        ("cache", with(CACHE, "protocol = \"udp\"")),
        ("db", with(DB, "protocol = \"udp\"")),
        ("web", with(WEB, "domains = [\"dev.acme.com\"]")),
        (
            "web",
            with(
                WEB,
                "domains = [\"dev.acme.com\"]\n  cert = \"a.pem\"\n  key = \"a.key\"",
            ),
        ),
        ("pg", with(PG, "routes = false")),
        ("pg", with(PG, "sleep = \"5m\"")),
        ("pg", with(PG, "enabled = false")),
        ("pg", with(PG, "port = 6000")),
        ("pg", with(PG, "listen = \"127.0.0.1:6001\"")),
        ("pg", with(PG, "after = [task.seed]")),
        ("web", with(WEB, "sleep = \"5m\"")),
        ("web", with(WEB, "env = { A = \"b\" }")),
        ("web", with(WEB, "after = [started(task.seed)]")),
        ("cache", with(CACHE, "ready = tcp()")),
        ("seed", with(SEED, "outputs = [\"bin/x\"]")),
        ("db", with(DB, "host_port = 5433")),
        ("db", with(DB, "user = \"me\"")),
        // A url that changed too does not hide what changed beside it.
        (
            "db",
            with(DB, "protocol = \"udp\"").replace("/shop", "/store"),
        ),
    ] {
        let now = s.shape(&now).block_fingerprints();
        let changed: Vec<&String> = now
            .iter()
            .filter(|(n, p)| !p.runs_as(&then[*n]))
            .map(|(n, _)| n)
            .collect();
        assert_eq!(changed, [name], "{name}");
    }
    // The cert alone, and the key alone.
    let pair = |cert: &str, key: &str| {
        let line = format!("domains = [\"dev.acme.com\"]\n  cert = \"{cert}\"\n  key = \"{key}\"");
        s.shape(&with(WEB, &line)).block_fingerprints()["web"].clone()
    };
    let then = pair("a.pem", "a.key");
    assert!(!then.runs_as(&pair("b.pem", "a.key")));
    assert!(!then.runs_as(&pair("a.pem", "b.key")));
}

/// One edit for each stack-wide setting: the setting it belongs to differs, and nothing else. (`listen` has a print
/// too, but a stack-wide one can no longer be written.)
#[test]
fn an_edit_to_a_stack_wide_setting_changes_its_print() {
    let s = Stack::new("settings");
    let then = s.shape(BASE).setting_prints();
    let top = |line: &str| format!("{line}\n{BASE}");
    for (name, now) in [
        ("stack", BASE.replace("stack = \"s\"", "stack = \"t\"")),
        ("home", top("home = \"elsewhere\"\ndata_dir = \"d\"")),
        ("data_dir", top("data_dir = \"d\"")),
        ("defaults", BASE.replace("names = true", "names = false")),
        ("defaults", with(DEFAULTS, "sleep = \"9m\"")),
        ("defaults", with(DEFAULTS, "log_size = \"3MB\"")),
        ("defaults", with(DEFAULTS, "log_runs = 3")),
        (
            "tls",
            top("tls {\n  cert = \"a.pem\"\n  key = \"a.key\"\n}"),
        ),
        ("tls", top("tls {\n  required = true\n}")),
    ] {
        let now = s.shape(&now).setting_prints();
        assert!(now.keys().eq(then.keys()));
        let changed: Vec<&str> = now
            .iter()
            .filter(|(n, p)| then[*n] != **p)
            .map(|(n, _)| n.as_str())
            .collect();
        assert!(changed.contains(&name), "{name}: {changed:?}");
        if name != "home" {
            assert_eq!(changed, [name]);
        }
    }
}

/// What changes nothing that runs: a comment, where a block is in the file, an output (read again with the urls), and
/// a url, which has its own print.
#[test]
fn what_runs_nothing_changes_no_print() {
    let s = Stack::new("nothing");
    let then = s.shape(BASE);
    let (head, db) = BASE.split_at(BASE.find(DB).unwrap());
    let (first, rest) = head.split_at(head.find(PG).unwrap());
    for now in [
        format!("# a comment\n{BASE}"),
        format!("{first}{db}{rest}"),
        format!("{BASE}output \"o\" {{\n  value = \"v\"\n}}\n"),
        BASE.replace("/shop", "/store"),
    ] {
        let cfg = s.shape(&now);
        assert_eq!(cfg.setting_prints(), then.setting_prints(), "{now}");
        for (n, p) in cfg.block_fingerprints() {
            assert!(p.runs_as(&then.block_fingerprints()[&n]), "{n} in {now}");
        }
    }
}

/// Another shared container is an edit `doze up` sees, to that block alone.
#[test]
fn another_shared_container_changes_the_print_of_its_use() {
    let s = Stack::new("uses");
    let of = |body: &str| {
        s.shape(&format!("{BASE}use \"d\" {{{body}}}\n"))
            .block_fingerprints()
    };
    let then = of("\n  container = \"postgres\"\n");
    let now = of("\n  container = \"mysql\"\n");
    let changed: Vec<&String> = now
        .iter()
        .filter(|(n, p)| !p.runs_as(&then[*n]))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(changed, ["d"]);
    // Leaving the container out is naming it by the label.
    assert!(of("").eq(&of("\n  container = \"d\"\n")));
}

/// The shared stack's daemon reads `per_stack` as it starts, so an edit to any of it is one `doze up` sees.
#[test]
fn an_edit_to_per_stack_changes_the_print_of_its_container() {
    let s = Stack::new("per-stack");
    let shared = s.0.join("home/.doze/shared");
    std::fs::create_dir_all(&shared).unwrap();
    let of = |inner: &str| {
        let source = format!(
            "container \"db\" {{\n  image = \"a\"\n  port = 1\n  per_stack {{\n{inner}\n  }}\n}}\n"
        );
        s.shape_in(&shared, &source).block_fingerprints()["db"].clone()
    };
    let then = of("setup = \"a\"\nremove = \"a\"\nurl = \"db://$HOST\"");
    for now in [
        "setup = \"b\"\nremove = \"a\"\nurl = \"db://$HOST\"",
        "setup = \"a\"\nremove = \"b\"\nurl = \"db://$HOST\"",
        "setup = \"a\"\nremove = \"a\"\nurl = \"db://$HOST/$STACK\"",
        "setup = \"a\"\nurl = \"db://$HOST\"",
    ] {
        assert!(!then.runs_as(&of(now)), "{now}");
    }
    let numbered = |n: u32| of(&format!("url = \"db://$HOST/$NUMBER\"\nnumbers = {n}"));
    assert!(!numbered(1).runs_as(&numbered(2)));
}
