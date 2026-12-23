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
