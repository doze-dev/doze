//! A module block's arguments against the schema its module declares: the shape pass and the full load both say, at the
//! argument, what the module would only say when it first woke.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;

use doze_config::modules::{ModuleInfo, Modules};
use doze_config::{Config, Error, Options, load, load_shape};
use doze_module_proto::msg::hello::{Attr, BlockSchema, Schema, Type};
use std::collections::BTreeMap;
use support::OracleHost;

fn attr(name: &str, ty: Type, required: bool) -> Attr {
    Attr {
        name: name.into(),
        ty,
        required,
        default: None,
        doc: String::new(),
        since: None,
        until: None,
    }
}

/// A database module with a labelled `role` block, and one that declares no schema at all.
struct Schemas;

impl Modules for Schemas {
    fn lookup(&self, ty: &str, _version: &str) -> Option<ModuleInfo> {
        self.cached(ty)
    }
    fn cached(&self, ty: &str) -> Option<ModuleInfo> {
        matches!(ty, "postgres" | "valkey").then(|| ModuleInfo {
            default_port: 5432,
            ..ModuleInfo::default()
        })
    }
    fn names(&self) -> Vec<String> {
        vec!["postgres".into(), "valkey".into()]
    }
    fn arguments(&self, ty: &str, _version: &str) -> Option<Schema> {
        (ty == "postgres").then(|| Schema {
            attrs: vec![
                attr("max_connections", Type::Number, false),
                attr("owner", Type::String, true),
                attr("extensions", Type::List(Box::new(Type::String)), false),
                attr("settings", Type::Map(Box::new(Type::String)), false),
            ],
            blocks: vec![BlockSchema {
                name: "role".into(),
                labels: vec!["name".into()],
                repeated: true,
                doc: String::new(),
                schema: Schema {
                    attrs: vec![
                        attr("password", Type::String, false),
                        attr("login", Type::Bool, true),
                    ],
                    blocks: vec![],
                },
            }],
        })
    }
}

fn run(name: &str, body: &str, shape: bool) -> Result<Config, Error> {
    let root = std::env::temp_dir().join(format!("doze-config-args-{}-{name}", std::process::id()));
    let (dir, home) = (root.join("stack"), root.join("home"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(dir.join("doze.hcl"), body).unwrap();
    let host = OracleHost {
        home,
        cwd: dir,
        zone: None,
    };
    let opts = Options {
        host: &host,
        modules: &Schemas,
        vars: BTreeMap::new(),
        version: "dev".into(),
        shares: &doze_config::NoShares,
    };
    let out = if shape {
        load_shape("doze.hcl", &opts)
    } else {
        load("doze.hcl", &opts)
    };
    let _ = std::fs::remove_dir_all(&root);
    out
}

/// The first mistake: summary, detail, and where it is (line, column).
fn first(e: &Error) -> (String, String, (u32, u32)) {
    let d = e.diags.iter().next().expect("a positioned diagnostic");
    let at = d.subject.unwrap().start;
    (d.summary.clone(), d.detail.clone(), (at.line, at.column))
}

fn block(inner: &str) -> String {
    format!("module postgres \"db\" {{\n  version = 16\n  owner   = \"app\"\n{inner}}}\n")
}

#[test]
fn a_typo_in_an_argument_is_said_where_it_is_with_the_nearest_name() {
    for shape in [true, false] {
        let e = run("typo", &block("  max_conections = 100\n"), shape).unwrap_err();
        assert_eq!(
            first(&e),
            (
                "Unsupported argument".into(),
                "An argument named \"max_conections\" is not expected here. Did you mean \"max_connections\"?".into(),
                (4, 3)
            )
        );
    }
}

#[test]
fn a_block_the_module_does_not_have_is_unsupported() {
    let e = run(
        "block",
        &block("  rol \"app\" {\n    login = true\n  }\n"),
        true,
    )
    .unwrap_err();
    let (summary, detail, at) = first(&e);
    assert_eq!(summary, "Unsupported block type");
    assert!(detail.ends_with("Did you mean \"role\"?"), "{detail}");
    assert_eq!(at, (4, 3));
}

#[test]
fn a_value_of_the_wrong_type_is_said_at_the_value() {
    for shape in [true, false] {
        let e = run("type", &block("  max_connections = \"100\"\n"), shape).unwrap_err();
        let (summary, detail, at) = first(&e);
        assert_eq!(summary, "Incorrect value type");
        assert_eq!(
            detail,
            "The argument \"max_connections\" takes a number, but it is a string."
        );
        assert_eq!(at, (4, 21));
    }
    let e = run("elem", &block("  extensions = [\"pg_trgm\", 3]\n"), true).unwrap_err();
    assert_eq!(
        first(&e).1,
        "The argument \"extensions\" takes a list of strings, but the value at [1] is a number."
    );
    let e = run("map", &block("  settings = { work_mem = [64] }\n"), false).unwrap_err();
    assert!(
        first(&e)
            .1
            .contains("the value at [\"work_mem\"] is a list"),
        "{}",
        first(&e).1
    );
}

#[test]
fn a_missing_required_argument_is_said_at_the_block() {
    let src = "module postgres \"db\" {\n  version = 16\n}\n";
    let e = run("required", src, true).unwrap_err();
    assert_eq!(
        first(&e),
        (
            "Missing required argument".into(),
            "The argument \"owner\" is required, but no definition was found.".into(),
            (1, 1)
        )
    );
}

#[test]
fn a_nested_block_is_checked_too() {
    let e = run(
        "nested",
        &block("  role \"app\" {\n    login = true\n    passwrd = \"x\"\n  }\n"),
        true,
    )
    .unwrap_err();
    let (summary, detail, at) = first(&e);
    assert_eq!(summary, "Unsupported argument");
    assert!(detail.ends_with("Did you mean \"password\"?"), "{detail}");
    assert_eq!(at, (6, 5));
    let e = run(
        "nested-required",
        &block("  role \"app\" {\n    password = \"x\"\n  }\n"),
        false,
    )
    .unwrap_err();
    assert_eq!(first(&e).0, "Missing required argument");
    let e = run("label", &block("  role {\n    login = true\n  }\n"), true).unwrap_err();
    assert_eq!(first(&e).0, "Wrong number of labels");
}

#[test]
fn a_block_that_fits_its_schema_loads_and_a_module_with_no_schema_is_left_alone() {
    let ok = block(
        "  max_connections = 100\n  extensions = [\"pg_trgm\"]\n  role \"app\" {\n    login = true\n  }\n",
    );
    for shape in [true, false] {
        run("ok", &ok, shape).unwrap();
        run(
            "free",
            "module valkey \"c\" {\n  version = 9\n  anything = 1\n}\n",
            shape,
        )
        .unwrap();
    }
}

#[test]
fn what_another_block_publishes_is_not_typed_in_the_shape_pass() {
    let src = "module valkey \"c\" {\n  version = 9\n}\nmodule postgres \"db\" {\n  version = 16\n  owner = \"a\"\n  max_connections = module.c.port\n}\n";
    run("stand-in", src, true).unwrap();
}

/// What the module itself accepts is not called a mistake: HCL's numbers and bools in a map of strings, a label written
/// as an argument, and blocks written as a list of objects.
#[test]
fn what_the_module_reads_is_not_refused() {
    let src = block(
        "  settings = { work_mem = 64, fsync = false }\n  role {\n    name = \"app\"\n    login = true\n  }\n",
    );
    run("lenient", &src, true).unwrap();
    run(
        "as-list",
        &block("  role = [{ name = \"a\", login = true }]\n"),
        false,
    )
    .unwrap();
    let e = run("not-a-list", &block("  role = \"a\"\n"), true).unwrap_err();
    assert!(
        first(&e)
            .1
            .ends_with("Did you mean to define a block of type \"role\"?")
    );
}

/// What reads the url of a shared container has no value to check until somebody has answered: no type is wrong yet.
#[test]
fn an_argument_that_reads_a_url_nobody_has_answered_is_not_checked() {
    let src = format!(
        "container \"common\" {{\n  image = \"postgres:18\"\n  shared = true\n}}\n{}",
        block(
            "  max_connections = split(\"/\", container.common.url)[3]\n  extensions = split(\",\", container.common.url)\n"
        )
    );
    for shape in [true, false] {
        run("shared", &src, shape).unwrap();
    }
    // Its name still is.
    let src = src.replace("extensions", "extension");
    let e = run("shared", &src, false).unwrap_err();
    assert_eq!(first(&e).0, "Unsupported argument");
}
