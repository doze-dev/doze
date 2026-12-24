//! `env()` and the project's `.env` (docs/port/core/behaviours/dotenv.md, D20 to D26): which wins, that both passes
//! read it, and what is said when it does not help.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;

use doze_config::{Config, Error, NoShares, Options, load, load_shape};
use std::collections::BTreeMap;
use std::path::PathBuf;
use support::{Fixtures, OracleHost};

/// A project's folder. The environment sets PATH, HOME, and DOZE_ZONE to nothing.
struct Project(PathBuf);

impl Project {
    fn new(name: &str, env: Option<&str>) -> Project {
        let dir = std::env::temp_dir().join(format!("doze-dotenv-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let p = Project(dir);
        if let Some(env) = env {
            p.write(".env", env);
        }
        p
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    fn at(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }

    /// Both passes, which agree on every value here.
    fn both(&self, path: &str) -> Result<Config, Error> {
        let host = OracleHost {
            home: self.0.join("home"),
            cwd: self.0.clone(),
            zone: Some(String::new()),
        };
        let opts = Options {
            host: &host,
            modules: &Fixtures,
            vars: BTreeMap::new(),
            version: "dev".into(),
            shares: &NoShares,
        };
        let shape = load_shape(path, &opts);
        let full = load(path, &opts);
        match (shape, full) {
            (Ok(s), Ok(f)) => {
                assert_eq!(env(&s), env(&f));
                assert_eq!(s.warnings, f.warnings);
                Ok(f)
            }
            (Err(s), Err(f)) => {
                assert_eq!(s.text, f.text);
                Err(f)
            }
            (s, f) => panic!("{s:?}\n{f:?}"),
        }
    }

    /// An app whose `V` is `value`.
    fn app(&self, value: &str) -> Result<Config, Error> {
        self.write(
            "doze.hcl",
            &format!("app \"a\" {{\n  run = \"x\"\n  env = {{ V = {value} }}\n}}\n"),
        );
        self.both("doze.hcl")
    }

    fn v(&self, value: &str) -> String {
        env(&self.app(value).unwrap())["V"].clone()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn env(cfg: &Config) -> BTreeMap<String, String> {
    cfg.instance("a").unwrap().command().unwrap().env.clone()
}

#[test]
fn the_environment_then_dotenv_then_the_default() {
    let p = Project::new(
        "order",
        Some("PATH=/never\nDOZE_ZONE=never\nKEY=\"from .env\" # c\nEMPTY=\n"),
    );
    for (value, is) in [
        ("env(\"PATH\")", "/usr/bin:/bin"),
        // Set to nothing is set.
        ("env(\"DOZE_ZONE\", \"d\")", ""),
        ("env(\"KEY\")", "from .env"),
        ("env(\"KEY\", \"d\")", "from .env"),
        ("env(\"EMPTY\", \"d\")", ""),
        ("env(\"NOT_SET\", \"d\")", "d"),
        ("env(\"NOT_SET\")", ""),
    ] {
        assert_eq!(p.v(value), is, "{value}");
    }
}

/// Only what `env()` asks for is taken: no app is given the file, and doze's own variables are the environment's.
#[test]
fn nothing_else_is_taken_from_it() {
    let p = Project::new("only", Some("KEY=k\nOTHER=o\nDOZE_VAR_x=never\n"));
    let cfg = p.app("env(\"KEY\")").unwrap();
    assert_eq!(env(&cfg), BTreeMap::from([("V".into(), "k".into())]));
    p.write(
        "doze.hcl",
        "variable \"x\" {\n  default = \"d\"\n}\napp \"a\" {\n  run = \"x\"\n  env = { V = var.x }\n}\n",
    );
    assert_eq!(env(&p.both("doze.hcl").unwrap())["V"], "d");
}

/// It is the one beside doze.hcl, wherever doze is run; and the files beside doze.hcl read it too.
#[test]
fn it_is_beside_the_config() {
    let p = Project::new("where", Some("KEY=here\nFROM_AUTO=auto\n"));
    std::fs::create_dir(p.0.join("sub")).unwrap();
    p.write("sub/.env", "KEY=sub\n");
    let app = "app \"a\" {\n  run = \"x\"\n  env = { V = env(\"KEY\") }\n}\n";
    p.write("sub/doze.hcl", app);
    for path in ["sub/doze.hcl", "sub", &p.at("sub/doze.hcl"), &p.at("sub")] {
        assert_eq!(env(&p.both(path).unwrap())["V"], "sub", "{path}");
    }
    p.write("doze.hcl", "variable \"x\" {}\n");
    p.write("a.auto.doze.vars", "x = env(\"FROM_AUTO\")\n");
    p.write("more.doze.hcl", &app.replace("env(\"KEY\")", "var.x"));
    assert_eq!(env(&p.both("doze.hcl").unwrap())["V"], "auto");
}

#[test]
fn an_edit_to_a_value_is_an_edit_to_the_block_that_reads_it() {
    let p = Project::new("edit", Some("KEY=1\nOTHER=1\n"));
    let print = |p: &Project| p.app("env(\"KEY\")").unwrap().block_fingerprints()["a"].clone();
    let then = print(&p);
    p.write(".env", "KEY=1\nOTHER=2\n");
    assert!(print(&p).runs_as(&then));
    p.write(".env", "KEY=2\nOTHER=2\n");
    assert!(!print(&p).runs_as(&then));
}

/// Its value is as secret as the environment's: through a sensitive variable.
#[test]
fn a_value_through_a_sensitive_variable_is_a_secret() {
    let p = Project::new("secret", Some("KEY=hunter22\n"));
    p.write(
        "doze.hcl",
        "variable \"k\" {\n  default = env(\"KEY\")\n  sensitive = true\n}\napp \"a\" {\n  run = \"x ${var.k}\"\n  env = { V = var.k }\n}\noutput \"o\" {\n  value = var.k\n}\n",
    );
    let cfg = p.both("doze.hcl").unwrap();
    assert_eq!(env(&cfg)["V"], "hunter22");
    assert_eq!(cfg.instance("a").unwrap().run_shown(), "x ${var.k}");
    assert!(cfg.outputs["o"].sensitive);
}

#[test]
fn what_is_set_nowhere_is_said_with_where_doze_looked() {
    let p = Project::new("unset", Some("KEY=1\n"));
    let said = |p: &Project, value: &str| p.app(value).unwrap().warnings;
    let help = "set it, or give it a default, as in env(\"NOPE\", \"\")";
    assert_eq!(
        said(&p, "env(\"NOPE\")"),
        [format!(
            "env(\"NOPE\") is empty: NOPE is not set where doze runs, nor in {}; {help}",
            p.at(".env")
        )]
    );
    for fine in ["env(\"KEY\")", "env(\"PATH\")", "env(\"NOPE\", \"\")"] {
        assert_eq!(said(&p, fine), [""; 0], "{fine}");
    }
    std::fs::remove_file(p.0.join(".env")).unwrap();
    // A Python environment.
    for folder in [false, true] {
        if folder {
            std::fs::create_dir(p.0.join(".env")).unwrap();
        }
        assert_eq!(
            said(&p, "env(\"NOPE\")"),
            [format!(
                "env(\"NOPE\") is empty: NOPE is not set where doze runs, and there is no {}; {help}",
                p.at(".env")
            )]
        );
    }
}

/// Said where `env()` asks, default or not, and without a word of what is in the file. Not when the environment has it.
#[test]
fn a_file_that_cannot_be_read_is_an_error() {
    let p = Project::new("bad", None);
    std::fs::write(p.0.join(".env"), b"KEY=hunter2\xff\n").unwrap();
    for value in ["env(\"KEY\")", "env(\"KEY\", \"d\")"] {
        let e = p.app(value).unwrap_err();
        let why = format!("{} cannot be read: it is not UTF-8 text", p.at(".env"));
        assert!(e.text.contains(&why), "{}", e.text);
        assert!(e.text.contains("doze.hcl line 3"), "{}", e.text);
        assert!(!e.text.contains("hunter2"), "{}", e.text);
    }
    assert_eq!(p.v("env(\"PATH\")"), "/usr/bin:/bin");
}
