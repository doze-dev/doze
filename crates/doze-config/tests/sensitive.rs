//! `sensitive`: an output that says so, or reads a sensitive variable (directly or through a local), is marked; and a
//! refused value of a sensitive variable is not quoted in the error.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;

use doze_config::{Config, Error, Options, load};
use std::collections::BTreeMap;
use std::path::PathBuf;
use support::{Fixtures, OracleHost};

struct Project(PathBuf);

impl Project {
    fn new(name: &str, source: &str) -> Project {
        let root = std::env::temp_dir().join(format!(
            "doze-config-sensitive-{}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(root.join("stack")).unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();
        std::fs::write(root.join("stack/doze.hcl"), source).unwrap();
        Project(root)
    }

    fn load(&self, vars: &[(&str, &str)]) -> Result<Config, Error> {
        let host = OracleHost {
            home: self.0.join("home"),
            cwd: self.0.join("stack"),
            zone: None,
        };
        let opts = Options {
            host: &host,
            modules: &Fixtures,
            vars: vars
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect::<BTreeMap<_, _>>(),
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

const STACK: &str = r#"
stack = "s"
variable "token" {
  default   = "t0ps3cret"
  sensitive = true
}
variable "region" {
  default = "eu"
}
locals {
  header = "Bearer ${var.token}"
  site   = "https://${var.region}.example.com"
  both   = "${local.header}/${local.site}"
  which  = "token"
}
output "plain"   { value = var.region }
output "direct"  { value = var.token }
output "local"   { value = local.header }
output "chained" { value = local.both }
output "public"  { value = local.site }
output "whole"   { value = jsonencode(var) }
output "picked"  { value = var[local.which] }
output "looped"  { value = join(",", [for k, v in var : v]) }
output "locals"  { value = jsonencode(local) }
output "marked" {
  value     = "x"
  sensitive = true
}
"#;

#[test]
fn an_output_is_sensitive_when_it_says_so_or_reads_a_sensitive_variable() {
    let cfg = Project::new("outputs", STACK).load(&[]).unwrap();
    let sensitive = |n: &str| cfg.outputs[n].sensitive;
    // A read that names no variable may read any of them.
    for n in ["whole", "picked", "looped", "locals"] {
        assert!(sensitive(n), "{n}: {}", cfg.outputs[n].value);
    }
    for n in ["direct", "local", "chained", "marked"] {
        assert!(sensitive(n), "{n}");
    }
    for n in ["plain", "public"] {
        assert!(!sensitive(n), "{n}");
    }
    assert_eq!(
        cfg.outputs["direct"].value, "t0ps3cret",
        "the value is kept"
    );
}

/// A `url` that reads a sensitive variable is as secret as it is, whoever reads it: directly, through a local, in a
/// longer string, or the whole block. What else the block says, and another block's url, are not.
#[test]
fn a_url_that_reads_a_sensitive_variable_is_sensitive() {
    let src = r#"
stack = "s"
variable "pw" {
  default   = "t0ps3cret"
  sensitive = true
}
locals {
  pw = var.pw
}
container "db" {
  image = "m"
  port  = 5432
  url   = "postgres://u:${urlencode(var.pw)}@$HOST:$PORT"
}
service "cache" {
  run  = "x"
  port = 6379
  url  = "redis://:${local.pw}@$HOST:$PORT"
}
service "open" {
  run  = "x"
  port = 6380
  url  = "redis://$HOST:$PORT"
}
output "container" { value = container.db.url }
output "service"   { value = service.cache.url }
output "within"    { value = "at ${container.db.url}/x" }
output "whole"     { value = jsonencode(service.cache) }
output "each"      { value = join(",", [for b in [container.db] : b.url]) }
output "address"   { value = container.db.address }
output "open"      { value = service.open.url }
"#;
    let cfg = Project::new("url", src).load(&[]).unwrap();
    for (n, want) in [
        ("container", true),
        ("service", true),
        ("within", true),
        ("whole", true),
        ("each", true),
        ("address", false),
        ("open", false),
    ] {
        assert_eq!(cfg.outputs[n].sensitive, want, "{n}");
    }
    assert!(cfg.outputs["container"].value.contains("t0ps3cret"));
}

const NUMBER: &str = "stack = \"s\"\nvariable \"pin\" {\n  type      = number\n  default   = 1\n  sensitive = SENSITIVE\n}\n";

#[test]
fn a_refused_sensitive_value_is_not_quoted() {
    let hidden = Project::new("hidden", &NUMBER.replace("SENSITIVE", "true"));
    let e = hidden.load(&[("pin", "hunter2")]).unwrap_err();
    let text = format!("{e:?} {}", e.text);
    assert!(!text.contains("hunter2"), "{text}");
    let shown = Project::new("shown", &NUMBER.replace("SENSITIVE", "false"));
    let e = shown.load(&[("pin", "hunter2")]).unwrap_err();
    assert!(format!("{e:?} {}", e.text).contains("hunter2"));
}
