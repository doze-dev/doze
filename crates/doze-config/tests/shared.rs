//! `shared = true` on a container (`src/shared.rs`): what may stand beside it, which images it takes, what its
//! references read in each pass, and who is asked.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;
#[path = "support/world.rs"]
mod world;

use doze_config::container_vm::{EngineHost, warnings_on};
use doze_config::shared_image::SharedImage;
use doze_config::{Config, Joined, Kind, NoShares, Shares, Who};
use doze_engine::outside::{Outside, Ready};
use std::collections::BTreeMap;
use std::sync::Mutex;
use world::{World, said};

/// Answers, and keeps what it was asked.
#[derive(Default)]
struct Recording {
    asked: Mutex<Vec<String>>,
    refuse: &'static str,
}

impl Shares for Recording {
    fn join(&self, who: Who<'_>, image: &SharedImage) -> Result<Option<Joined>, String> {
        let folder = std::path::Path::new(who.dir).file_name().unwrap();
        self.asked.lock().unwrap().push(format!(
            "{} in {} names={}: {image}",
            who.stack,
            folder.display(),
            who.names
        ));
        if !self.refuse.is_empty() {
            return Err(self.refuse.to_owned());
        }
        let host = if who.names {
            "postgres-18.shared.doze"
        } else {
            "127.0.0.1"
        };
        Ok(Some(Joined {
            address: format!("{host}:5432"),
            url: format!("postgres://{}:0f3c@{host}:5432/{}", who.stack, who.stack),
        }))
    }
}

/// Fails the test when it is asked where a container is.
struct Nobody;

impl Shares for Nobody {
    fn join(&self, _who: Who<'_>, image: &SharedImage) -> Result<Option<Joined>, String> {
        panic!("the shape pass asked about {image}")
    }
}

const NAMES: &str = "stack = \"market\"\ndefaults {\n  names = true\n}\n";

const DB: &str = "container \"db\" {\n  image  = \"postgres:18\"\n  shared = true\n}\n";

const API: &str = "app \"api\" {\n  run = \"api\"\n  env = { DATABASE_URL = container.db.url, AT = container.db.address }\n}\n";

const OWN: &str = "leave shared out, and the container is this project's own";

fn env(cfg: &Config, name: &str) -> BTreeMap<String, String> {
    let i = cfg.instance(name).unwrap();
    i.command()
        .map(|c| c.env.clone())
        .or_else(|| i.container().map(|c| c.env.clone()))
        .unwrap()
}

/// Both passes refuse `src` in the same words, asking nobody.
fn refused(src: &str) -> String {
    let w = World::new();
    let shape = said(&w.shape(src, &Nobody).unwrap_err());
    assert_eq!(said(&w.load(src, &Nobody).unwrap_err()), shape, "{src}");
    shape
}

#[test]
fn it_is_a_container_this_stack_does_not_run() {
    let cfg = World::new().shape(DB, &Nobody).unwrap();
    let db = cfg.instance("db").unwrap();
    assert_eq!((db.kind(), db.enabled, db.port), (Kind::Container, true, 0));
    assert_eq!(db.shared().unwrap().to_string(), "postgres:18");
    assert!(db.container().is_none(), "nothing here says how to run it");
    assert!(cfg.warnings.is_empty(), "{:?}", cfg.warnings);
}

#[test]
fn image_is_all_that_stands_beside_it() {
    let refuses = |line: u32, word: &str| {
        format!(
            "{line}:3 | container \"db\": {word} has no place beside shared = true | a container that projects share is set up the same for each of them; {OWN}"
        )
    };
    for (inner, word) in [
        ("port = 5432", "port"),
        ("host_port = 5432", "host_port"),
        ("protocol = \"tcp\"", "protocol"),
        ("env = {}", "env"),
        ("env_file = \".env\"", "env_file"),
        ("command = [\"x\"]", "command"),
        ("entrypoint = [\"x\"]", "entrypoint"),
        ("ready = tcp()", "ready"),
        ("ready_timeout = \"1s\"", "ready_timeout"),
        ("sleep = \"never\"", "sleep"),
        ("platform = \"linux/amd64\"", "platform"),
        ("user = \"x\"", "user"),
        ("workdir = \"/\"", "workdir"),
        ("trust_doze_ca = false", "trust_doze_ca"),
        ("init = false", "init"),
        ("url = \"db://$HOST\"", "url"),
        ("after = []", "after"),
        ("enabled = false", "enabled"),
        ("count = 2", "count"),
        ("for_each = [\"a\"]", "for_each"),
        ("nonsense = 1", "nonsense"),
        ("volume \"data\" { path = \"/d\" }", "volume"),
        ("mount {}", "mount"),
        ("per_stack {}", "per_stack"),
    ] {
        let after = DB.replace("}\n", &format!("  {inner}\n}}\n"));
        assert_eq!(refused(&after), refuses(4, word), "{inner}");
        let before = DB.replace("{\n", &format!("{{\n  {inner}\n"));
        assert_eq!(refused(&before), refuses(2, word), "{inner}");
    }
    // The first of several, an argument or a block.
    let two = DB.replace("}\n", "  volume \"d\" {}\n  port = 1\n}\n");
    assert_eq!(refused(&two), refuses(4, "volume"));
}

#[test]
fn an_override_file_adds_nothing_to_it_either() {
    let w = World::new();
    let file = w.project().join("mine.override.doze.hcl");
    std::fs::write(&file, "container \"db\" {\n  port = 5432\n}\n").unwrap();
    let e = w.load(DB, &Nobody).unwrap_err();
    assert!(
        said(&e).starts_with("2:3 | container \"db\": port has no place"),
        "{e:?}"
    );
    assert!(e.text.contains("mine.override.doze.hcl"), "{}", e.text);
}

#[test]
fn shared_false_is_as_if_it_were_left_out() {
    let w = World::new();
    let with = |shared: &str| {
        let src = format!(
            "container \"db\" {{\n  image = \"mysql\"\n  port = 3306\n  count = 2\n{shared}  volume \"d\" {{ path = \"/d\" }}\n}}\n"
        );
        w.shape(&src, &Nobody).unwrap()
    };
    let (without, off) = (with(""), with("  shared = false\n"));
    assert_eq!(without.instances.len(), 2);
    assert_eq!(off.block_fingerprints(), without.block_fingerprints());
    assert_eq!(off.instances[0].shared(), None);
    assert_eq!(off.instances[0].container().unwrap().image, "mysql");
    // It may come from a variable.
    let var = |v: &str| {
        let src = format!(
            "variable \"s\" {{\n  default = {v}\n}}\n{}",
            DB.replace("= true", "= var.s")
        );
        w.shape(&src, &Nobody).unwrap()
    };
    assert!(var("true").instance("db").unwrap().shared().is_some());
    assert!(var("false").instance("db").unwrap().shared().is_none());
}

#[test]
fn shared_is_true_or_false_and_for_a_container() {
    let e = refused(&DB.replace("true", "[1]"));
    assert!(e.starts_with("3:12 | "), "{e}");
    let service = "service \"db\" {\n  run = \"x\"\n  shared = true\n}\n";
    let e = refused(service);
    assert!(e.starts_with("3:3 | Unsupported argument"), "{e}");
}

#[test]
fn an_image_says_which_version_the_data_is_for() {
    for image in ["postgres", "postgres:latest", "postgres:alpine"] {
        assert_eq!(
            refused(&DB.replace("postgres:18", image)),
            format!(
                "2:3 | container \"db\": \"{image}\" does not say which version the data is for: write one in its tag, as in \"postgres:18\" | {OWN}"
            )
        );
    }
    let e = refused(&DB.replace("postgres:18", "a b"));
    assert!(
        e.starts_with("2:3 | container \"db\": \"a b\" is not an image"),
        "{e}"
    );
    assert_eq!(
        refused("container \"db\" {\n  shared = true\n}\n"),
        "1:1 | container \"db\": shared = true needs an image | projects that name the same image share one container, as in image = \"postgres:18\""
    );
}

#[test]
fn an_image_without_a_recipe_is_refused_with_those_there_are() {
    assert_eq!(
        refused(&DB.replace("postgres:18", "mysql:8")),
        format!(
            "2:3 | container \"db\": doze has no recipe for sharing mysql:8. It shares postgres (16 and later) and valkey/valkey | {OWN}"
        )
    );
    assert_eq!(
        refused(&DB.replace("postgres:18", "postgres:15.4")),
        format!(
            "2:3 | container \"db\": postgres:15.4 cannot be shared: before 16, a user who may create users can change everybody's. doze shares postgres (16 and later) and valkey/valkey | {OWN}"
        )
    );
    // The same name on another registry is another image.
    let e = refused(&DB.replace("postgres:18", "ghcr.io/library/postgres:18"));
    assert!(
        e.contains("no recipe for sharing ghcr.io/library/postgres:18"),
        "{e}"
    );
    for has in [
        "postgres:16",
        "docker.io/library/postgres:18.3",
        "valkey/valkey:9",
    ] {
        World::new()
            .shape(&DB.replace("postgres:18", has), &Nobody)
            .unwrap();
    }
}

#[test]
fn two_spellings_of_one_image_are_one_block() {
    let w = World::new();
    let print = |image: &str| {
        let src = DB.replace("postgres:18", image);
        w.shape(&src, &Nobody).unwrap().block_fingerprints()["db"].clone()
    };
    assert!(print("postgres:18") == print("docker.io/library/postgres:18"));
    assert!(!print("postgres:18.1").runs_as(&print("postgres:18.3")));
    // And turning it on is an edit `doze up` sees.
    let own = w
        .shape(
            "container \"db\" {\n  image = \"postgres:18\"\n}\n",
            &Nobody,
        )
        .unwrap();
    assert!(!own.block_fingerprints()["db"].runs_as(&print("postgres:18")));
}

#[test]
fn per_stack_is_refused_in_anybodys_file() {
    let src = "container \"db\" {\n  image = \"a\"\n  port = 1\n  per_stack {\n    url = \"a://$HOST\"\n  }\n}\n";
    let e = refused(src);
    assert!(e.starts_with("4:3 | Unsupported block type"), "{e}");
}

#[test]
fn a_use_block_is_no_block() {
    let e = refused("use \"db\" {\n  container = \"postgres\"\n}\n");
    assert!(e.starts_with("1:1 | "), "{e}");
    let e = refused("app \"a\" {\n  run = \"x\"\n  env = { A = use.db.url }\n}\n");
    assert!(e.starts_with("3:15 | Unknown variable"), "{e}");
}

#[test]
fn the_shape_pass_asks_nobody_and_the_full_load_asks_once_for_each() {
    let w = World::new();
    let src = format!("{DB}{}{API}", DB.replace("\"db\"", "\"other\""));
    let cfg = w.shape(&src, &Nobody).unwrap();
    assert_eq!(env(&cfg, "api")["DATABASE_URL"], "container.db.url");
    assert_eq!(env(&cfg, "api")["AT"], "127.0.0.1:0");

    let shares = Recording::default();
    let cfg = w.load(&format!("{NAMES}{src}"), &shares).unwrap();
    assert_eq!(
        *shares.asked.lock().unwrap(),
        [
            "market in market names=true: postgres:18",
            "market in market names=true: postgres:18"
        ]
    );
    assert_eq!(
        env(&cfg, "api")["DATABASE_URL"],
        "postgres://market:0f3c@postgres-18.shared.doze:5432/market"
    );
    assert_eq!(env(&cfg, "api")["AT"], "postgres-18.shared.doze:5432");
    assert!(cfg.warnings.is_empty(), "{:?}", cfg.warnings);
}

#[test]
fn its_other_references_read_as_any_containers() {
    let w = World::new();
    let read = |what: &str| {
        let src = format!("{NAMES}{DB}app \"a\" {{\n  run = \"x\"\n  env = {{ A = {what} }}\n}}\n");
        w.load(&src, &Recording::default())
    };
    for (what, is) in [
        ("container.db.name", "db"),
        ("container.db.host", "postgres-18.shared.doze"),
        ("container.db.port", "5432"),
    ] {
        assert_eq!(env(&read(what).unwrap(), "a")["A"], is, "{what}");
    }
    // It keeps no data in this stack.
    let e = said(&read("container.db.data").unwrap_err());
    assert!(e.contains("Unsupported attribute"), "{e}");
}

#[test]
fn reading_it_is_a_dependency_of_a_block_in_the_vm_too() {
    let src = format!(
        "{DB}{API}container \"web\" {{\n  image = \"web\"\n  env   = {{ URL = container.db.url }}\n}}\ntask \"seed\" {{\n  run   = \"seed\"\n  after = [container.db]\n}}\n"
    );
    let w = World::new();
    let shares = Recording::default();
    let cfg = w.load(&src, &shares).unwrap();
    for name in ["api", "web", "seed"] {
        let deps = &cfg.instance(name).unwrap().deps;
        let deps: Vec<_> = deps.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(deps, ["db"], "{name}");
    }
    // Names off: a loopback address, which is the container's own inside the VM.
    assert_eq!(
        env(&cfg, "web")["URL"],
        "postgres://market:0f3c@host.docker.internal:5432/market"
    );
    let linux = warnings_on(&cfg, EngineHost::Linux);
    assert!(
        linux
            .iter()
            .any(|m| m.contains("reads container \"db\"'s address")),
        "{linux:?}"
    );
    assert!(warnings_on(&cfg, EngineHost::Mac).is_empty());

    // Names on: the doze name, which reads the same in the VM.
    let cfg = w.load(&format!("{NAMES}{src}"), &shares).unwrap();
    assert_eq!(
        env(&cfg, "web")["URL"],
        "postgres://market:0f3c@postgres-18.shared.doze:5432/market"
    );
}

#[test]
fn it_listens_nowhere_in_this_stack() {
    let cfg = World::new().load(DB, &Recording::default()).unwrap();
    let i = cfg.instance("db").unwrap();
    assert_eq!(
        doze_config::instance_addr(i, &doze_config::NoModules).unwrap(),
        ""
    );
    assert!(i.domains.is_empty());
}

#[test]
fn an_output_that_reads_its_url_is_sensitive() {
    let w = World::new();
    let output = |value: &str| {
        let src = format!("{DB}output \"o\" {{\n  value = {value}\n}}\n");
        let cfg = w.load(&src, &Recording::default()).unwrap();
        (cfg.outputs["o"].sensitive, cfg.outputs["o"].value.clone())
    };
    for value in [
        "container.db.url",
        "container.db",
        "container.db[\"url\"]",
        "container[\"db\"].url",
        "join(\",\", [for c in container : c.url])",
        "jsonencode(values(container)[*].url)",
    ] {
        let (sensitive, value_is) = output(value);
        assert!(
            sensitive && value_is.contains("0f3c"),
            "{value}: {value_is}"
        );
    }
    assert!(!output("container.db.address").0);
}

#[test]
fn its_name_is_one_across_the_stack() {
    let e = refused(&format!("app \"db\" {{\n  run = \"x\"\n}}\n{DB}"));
    assert!(
        e.starts_with("4:1 | container \"db\": the name \"db\" is already taken"),
        "{e}"
    );
}

/// Nobody has answered for the url yet: what takes it apart is no mistake, in lint or in the shape pass.
#[test]
fn an_expression_over_the_url_loads_before_it_is_known() {
    let src = format!(
        "{DB}{}",
        r#"app "api" {
  run   = "api ${split("/", container.db.url)[3]}"
  port  = 80
  ready = http("/${split("/", container.db.url)[3]}")
  env   = {
    NAME = split("/", container.db.url)[3]
    PART = "db-${regex("[a-z]+$", container.db.url)}-x"
    SIDE = split("@", container.db.url)[1] == "x" ? "a" : "b"
  }
}
container "web" {
  image   = "web:1"
  command = ["serve", split("/", container.db.url)[3]]
  env     = { NAME = upper(split("/", container.db.url)[3]) }
}
module postgres "own" {
  version = 16
  owner   = split("/", container.db.url)[3]
}
output "name" {
  value = split("/", container.db.url)[3]
}
"#
    );
    let w = World::new();
    for cfg in [
        w.shape(&src, &Nobody).unwrap(),
        w.load(&src, &NoShares).unwrap(),
    ] {
        let api = env(&cfg, "api");
        assert_eq!(api["NAME"], "split(\"/\", container.db.url)[3]");
        assert!(api["PART"].starts_with("db-${regex("), "{api:?}");
        let run = &cfg.instance("api").unwrap().command().unwrap().run;
        assert_eq!(run, "api ${split(\"/\", container.db.url)[3]}");
        assert!(cfg.warnings.is_empty(), "{:?}", cfg.warnings);
    }
    let cfg = w.load(&src, &Recording::default()).unwrap();
    assert_eq!(env(&cfg, "api")["NAME"], "market");
    assert_eq!(env(&cfg, "web")["NAME"], "MARKET");
    assert_eq!(cfg.outputs["name"].value, "market");
}

#[derive(Debug)]
struct Asked(String);

impl Outside for Asked {
    fn ready(&self) -> doze_engine::stack::BoxFuture<'_, Result<Ready, String>> {
        Box::pin(async { Ok(Ready::default()) })
    }
    fn data(&self) -> doze_engine::stack::BoxFuture<'_, Result<String, String>> {
        Box::pin(async { Ok(String::new()) })
    }
    fn endpoint(&self) -> doze_engine::Endpoint {
        doze_engine::Endpoint::default()
    }
    fn not_ours(&self) -> String {
        self.0.clone()
    }
}

/// With nobody who can ask for it, the engine is given nothing to wait for; with somebody, it asks before each start of
/// what needs it. Its name publishes none.
#[test]
fn the_engine_asks_for_it_when_somebody_can() {
    use doze_config::stack::{Wiring, to_stack};
    let w = World::new();
    let cfg = w
        .load(&format!("{NAMES}{DB}{API}"), &Recording::default())
        .unwrap();
    assert_eq!(cfg.instance("api").unwrap().deps.len(), 1);
    let planner = |_: &doze_config::Instance| -> std::sync::Arc<dyn doze_engine::Planner> {
        panic!("nothing to plan")
    };
    let wiring = Wiring {
        planner: &planner,
        outside: &|_| None,
        extra_env: BTreeMap::new(),
        fetch: None,
    };
    let stack = to_stack(&cfg, &wiring);
    let names: Vec<_> = stack.services.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["api"]);
    assert!(stack.services[0].needs.is_empty());

    let asks = |i: &doze_config::Instance| -> Option<std::sync::Arc<dyn Outside>> {
        i.shared()
            .map(|image| std::sync::Arc::new(Asked(image.to_string())) as _)
    };
    let asking = Wiring {
        outside: &asks,
        ..wiring
    };
    let stack = to_stack(&cfg, &asking);
    let needs = &stack.service("api").unwrap().needs;
    assert_eq!(needs.len(), 1, "{needs:?}");
    let kind = &stack.service(&needs[0].name).unwrap().kind;
    assert!(
        matches!(kind, doze_engine::stack::Kind::Outside(_)),
        "{kind:?}"
    );

    // `my_db` and `my-db` would both publish my-db.market.doze, were one of them not shared.
    let other = "app \"my-db\" {\n  run = \"x\"\n}\n";
    let shared = DB.replace("\"db\"", "\"my_db\"");
    w.load(&format!("{NAMES}{shared}{other}"), &Recording::default())
        .unwrap();
    let own = shared.replace("  shared = true\n", "");
    let e = w
        .load(&format!("{NAMES}{own}{other}"), &NoShares)
        .unwrap_err();
    assert!(e.to_string().contains("domain conflict"), "{e}");
}

#[test]
fn why_it_cannot_be_had_is_said_at_the_block() {
    let shares = Recording {
        refuse: "its container is not running",
        ..Recording::default()
    };
    let e = World::new().load(DB, &shares).unwrap_err();
    assert_eq!(
        said(&e),
        "1:1 | container \"db\": its container is not running | "
    );
}

#[test]
fn the_answer_does_not_print_the_password() {
    let j = Joined {
        address: "a:1".into(),
        url: "postgres://market:0f3c@a:1/market".into(),
    };
    assert!(!format!("{j:?}").contains("0f3c"));
}
