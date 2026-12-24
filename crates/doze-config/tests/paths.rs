//! Where a path in doze.hcl is relative to (difference 16 in `differences.rs`): the stack's base folder
//! (`defaults.dir`), `env_file` following the block's `dir`, the `path` variables, and `tls`, `home` and `data_dir`
//! anchored to the config folder whatever folder the process starts in. Go had none of this, so there is no oracle
//! answer to hold it to.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;

use doze_config::model::Spec;
use doze_config::{Config, Error, Options, load};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use support::{Fixtures, OracleHost};

/// `rel` under `base`, with this platform's separators.
fn under(base: &str, rel: &str) -> String {
    rel.split('/')
        .fold(PathBuf::from(base), |p, part| p.join(part))
        .to_string_lossy()
        .into_owned()
}

/// An absolute path on this platform, written with `/` as doze.hcl can: `/srv/work`, or `C:/srv/work` on Windows.
fn rooted(p: &str) -> String {
    if cfg!(windows) {
        format!("C:{p}")
    } else {
        p.to_owned()
    }
}

/// A path respelled with this platform's separators.
fn native(p: &str) -> String {
    let parts: PathBuf = Path::new(p).components().collect();
    parts.to_string_lossy().into_owned()
}

/// A throwaway project, and a folder the process starts in that is not the project's, removed when dropped.
struct Project {
    root: PathBuf,
}

impl Project {
    fn new(name: &str, files: &[(&str, &str)]) -> Project {
        let root =
            std::env::temp_dir().join(format!("doze-config-paths-{}-{name}", std::process::id()));
        for d in ["stack", "home", "elsewhere"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        for (n, text) in files {
            let at = root.join("stack").join(n);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
        Project { root }
    }

    fn stack(&self) -> String {
        self.root.join("stack").to_string_lossy().into_owned()
    }

    /// Loads `doze.hcl` by its full path, from a working folder that is not the project's.
    fn load(&self) -> Result<Config, Error> {
        let host = OracleHost {
            home: self.root.join("home"),
            cwd: self.root.join("elsewhere"),
            zone: None,
        };
        let opts = Options {
            host: &host,
            modules: &Fixtures,
            vars: BTreeMap::new(),
            version: "dev".into(),
            shares: &doze_config::NoShares,
        };
        load(&format!("{}/doze.hcl", self.stack()), &opts)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn loaded(name: &str, src: &str) -> (Project, Config) {
    let p = Project::new(name, &[("doze.hcl", src)]);
    let cfg = p.load().unwrap();
    (p, cfg)
}

fn said(e: &Error) -> String {
    e.diags.iter().next().map_or_else(
        || e.text.clone(),
        |d| format!("{} | {}", d.summary, d.detail),
    )
}

/// An instance's command: its folder and its env file.
fn paths(cfg: &Config, name: &str) -> (String, String) {
    let c = cfg.instance(name).and_then(|i| i.command()).unwrap();
    (c.dir.clone(), c.env_file.clone())
}

const RUNNABLES: &str = r#"
app "api" {
  run      = "x"
  dir      = "api"
  env_file = ".env"
}
app "web" {
  run      = "x"
  env_file = "web.env"
}
service "queue" {
  run      = "x"
  dir      = "queue"
  env_file = ".env"
}
task "build" {
  run      = "x"
  dir      = "build"
  env_file = ".env"
  manual   = true
}
"#;

#[test]
fn defaults_dir_is_the_base_of_every_block_dir() {
    let (p, cfg) = loaded(
        "base",
        &format!("defaults {{\n  dir = \"services\"\n}}\n{RUNNABLES}"),
    );
    let s = p.stack();
    assert_eq!(cfg.defaults.dir, under(&s, "services"));
    for (name, dir) in [
        ("api", "services/api"),
        ("web", "services"),
        ("queue", "services/queue"),
        ("build", "services/build"),
    ] {
        assert_eq!(paths(&cfg, name).0, under(&s, dir), "{name}");
    }
}

#[test]
fn defaults_dir_may_be_absolute_and_without_it_nothing_moves() {
    let work = rooted("/srv/work");
    let (p, cfg) = loaded(
        "abs",
        &format!(
            "defaults {{\n  dir = \"{work}\"\n}}\napp \"a\" {{\n  run = \"x\"\n  dir = \"b\"\n}}\n"
        ),
    );
    assert_eq!(paths(&cfg, "a").0, under(&native(&work), "b"));
    let (p2, plain) = loaded(
        "none",
        "app \"a\" {\n  run = \"x\"\n  dir = \"b\"\n}\napp \"c\" {\n  run = \"x\"\n}\n",
    );
    assert_eq!(plain.defaults.dir, "");
    assert_eq!(paths(&plain, "a").0, under(&p2.stack(), "b"));
    assert_eq!(paths(&plain, "c").0, p2.stack());
    drop(p);
}

#[test]
fn a_block_dir_that_is_absolute_ignores_defaults_dir() {
    let own = rooted("/opt/a");
    let (_p, cfg) = loaded(
        "blockabs",
        &format!(
            "defaults {{\n  dir = \"services\"\n}}\napp \"a\" {{\n  run = \"x\"\n  dir = \"{own}\"\n}}\n"
        ),
    );
    assert_eq!(paths(&cfg, "a").0, native(&own));
}

#[test]
fn env_file_is_read_from_the_blocks_dir() {
    let (p, cfg) = loaded("env", RUNNABLES);
    let s = p.stack();
    assert_eq!(
        paths(&cfg, "api"),
        (under(&s, "api"), under(&s, "api/.env"))
    );
    assert_eq!(paths(&cfg, "web"), (s.clone(), under(&s, "web.env")));
    assert_eq!(paths(&cfg, "queue").1, under(&s, "queue/.env"));
    assert_eq!(paths(&cfg, "build").1, under(&s, "build/.env"));
    let task = cfg.tasks.iter().find(|t| t.name == "build").unwrap();
    assert_eq!(task.env_file, under(&s, "build/.env"));
    let svc = cfg.service("queue").unwrap();
    assert_eq!(svc.env_file, under(&s, "queue/.env"));
}

#[test]
fn env_file_follows_defaults_dir_and_an_absolute_one_stays() {
    let own = rooted("/etc/abs.env");
    let src = format!(
        "defaults {{\n  dir = \"services\"\n}}\n{RUNNABLES}\napp \"abs\" {{\n  run = \"x\"\n  dir = \"abs\"\n  env_file = \"{own}\"\n}}\n"
    );
    let (p, cfg) = loaded("envbase", &src);
    let s = p.stack();
    assert_eq!(paths(&cfg, "api").1, under(&s, "services/api/.env"));
    assert_eq!(paths(&cfg, "web").1, under(&s, "services/web.env"));
    assert_eq!(paths(&cfg, "abs").1, native(&own));
}

#[test]
fn the_path_variables_are_the_config_folder() {
    let src = r#"
variable "base" {
  default = "${path.root}/var"
}
locals {
  here = "${path.dir}/local"
}
app "a" {
  run = "x"
  env = {
    ROOT  = path.root
    DIR   = path.dir
    VAR   = var.base
    LOCAL = local.here
  }
}
module fake "m" {
  version = 1
  port    = 7777
  where = path.root
}
"#;
    let (p, cfg) = loaded("vars", src);
    let s = p.stack();
    let c = cfg.instance("a").and_then(|i| i.command()).unwrap();
    assert_eq!(c.env["ROOT"], s);
    assert_eq!(c.env["DIR"], s);
    assert_eq!(c.env["VAR"], format!("{s}/var"));
    assert_eq!(c.env["LOCAL"], format!("{s}/local"));
    let Spec::Module(body) = &cfg.instance("m").unwrap().spec else {
        panic!("not a module");
    };
    assert_eq!(body.attrs["where"].as_str(), Some(s.as_str()));
}

#[test]
fn a_mistyped_path_variable_is_corrected() {
    let p = Project::new(
        "typo",
        &[(
            "doze.hcl",
            "app \"a\" {\n  run = \"x\"\n  dir = path.rot\n}\n",
        )],
    );
    let said = said(&p.load().unwrap_err());
    assert!(said.contains("Did you mean path.root?"), "{said}");
}

#[test]
fn a_relative_home_and_data_dir_are_the_config_folders_not_the_cwds() {
    let (p, cfg) = loaded(
        "home",
        "home     = \"h//x/\"\ndata_dir = \"./d\"\napp \"a\" {\n  run = \"x\"\n}\n",
    );
    let s = p.stack();
    assert_eq!(cfg.home, under(&s, "h/x"));
    assert_eq!(cfg.data_dir, under(&s, "d"));
    let (p, cfg) = loaded("home-only", "home = \"h\"\napp \"a\" {\n  run = \"x\"\n}\n");
    assert!(
        Path::new(&cfg.data_dir).starts_with(under(&p.stack(), "h/projects")),
        "{}",
        cfg.data_dir
    );
}

#[test]
fn an_absolute_home_stays() {
    let home = rooted("/srv/doze");
    let (_p, cfg) = loaded(
        "home-abs",
        &format!("home = \"{home}\"\napp \"a\" {{\n  run = \"x\"\n}}\n"),
    );
    assert_eq!(native(&cfg.home), native(&home));
}

#[test]
fn tls_files_are_read_from_the_config_folder() {
    let key = rooted("/etc/a.key");
    let (p, cfg) = loaded(
        "tls",
        &format!(
            "tls {{\n  cert = \"certs/a.pem\"\n  key  = \"{key}\"\n}}\napp \"a\" {{\n  run = \"x\"\n}}\n"
        ),
    );
    assert_eq!(cfg.tls.cert, under(&p.stack(), "certs/a.pem"));
    assert_eq!(cfg.tls.key, native(&key));
}

#[test]
fn an_apps_cert_and_key_are_read_from_the_config_folder() {
    let src = "defaults {\n  names = true\n}\napp \"a\" {\n  run = \"x\"\n  domains = [\"a.example.com\"]\n  cert = \"certs/a.pem\"\n  key = \"certs/a.key\"\n}\n";
    let p = Project::new(
        "appcert",
        &[("doze.hcl", src), ("certs/a.pem", ""), ("certs/a.key", "")],
    );
    let cfg = p.load().unwrap();
    let a = cfg.instance("a").unwrap();
    assert_eq!(a.cert, under(&p.stack(), "certs/a.pem"));
    assert_eq!(a.key, under(&p.stack(), "certs/a.key"));
}

fn warned(cfg: &Config) -> Vec<&str> {
    cfg.warnings.iter().map(String::as_str).collect()
}

#[test]
fn lint_warns_about_a_missing_dir_and_env_file() {
    let src = "app \"api\" {\n  run = \"x\"\n  dir = \"api\"\n  env_file = \".env\"\n}\n";
    let (p, cfg) = loaded("missing", src);
    let s = p.stack();
    let w = warned(&cfg);
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(
        w.iter().any(|m| m.contains("app \"api\": dir ")
            && m.contains(&format!("{} does not exist", under(&s, "api")))
            && m.contains("doze.hcl:1")),
        "{w:?}"
    );
    assert!(
        w.iter().any(|m| m.contains(&format!(
            "env_file {} does not exist",
            under(&s, "api/.env")
        ))),
        "{w:?}"
    );
}

#[test]
fn lint_is_quiet_when_they_exist_or_a_download_makes_the_folder() {
    let src = "app \"api\" {\n  run = \"x\"\n  dir = \"api\"\n  env_file = \".env\"\n}\nservice \"s\" {\n  run = \"x\"\n  download = \"https://example.com/s.tgz\"\n}\n";
    let p = Project::new("present", &[("doze.hcl", src), ("api/.env", "")]);
    let cfg = p.load().unwrap();
    assert!(cfg.warnings.is_empty(), "{:?}", cfg.warnings);
}

#[test]
fn lint_says_a_containers_env_file_is_not_moved_by_defaults_dir() {
    let src = "defaults {\n  dir = \"services\"\n}\ncontainer \"c\" {\n  image = \"busybox\"\n  env_file = \"c.env\"\n}\n";
    let (p, cfg) = loaded("container", src);
    let w = warned(&cfg);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        w[0].contains(&format!(
            "env_file {} does not exist",
            under(&p.stack(), "c.env")
        )),
        "{w:?}"
    );
    assert!(w[0].contains("defaults.dir does not move it"), "{w:?}");
}
