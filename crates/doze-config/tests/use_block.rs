//! `use` (`src/uses.rs`): what it declares, what its references read in each pass, who is asked, and what it refuses
//! and where.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/shared_home.rs"]
mod shared_home;
mod support;

use doze_config::container_vm::{EngineHost, warnings_on};
use doze_config::{Config, Joined, Kind, NoShares, Shares, Who};
use doze_engine::outside::{Outside, Ready};
use shared_home::{World, said};
use std::sync::Mutex;

/// A shared stack that answers, and keeps what it was asked.
#[derive(Default)]
struct Recording {
    asked: Mutex<Vec<String>>,
    no_url: bool,
    refuse: &'static str,
}

impl Shares for Recording {
    fn join(&self, who: Who<'_>, container: &str) -> Result<Option<Joined>, String> {
        let folder = std::path::Path::new(who.dir).file_name().unwrap();
        self.asked.lock().unwrap().push(format!(
            "{} in {} names={}: {container}",
            who.stack,
            folder.display(),
            who.names
        ));
        if !self.refuse.is_empty() {
            return Err(self.refuse.to_owned());
        }
        let host = if who.names {
            format!("{container}.shared.doze")
        } else {
            "127.0.0.1".into()
        };
        let url = if self.no_url {
            String::new()
        } else {
            format!("postgres://{}:0f3c@{host}:5432/{}", who.stack, who.stack)
        };
        Ok(Some(Joined {
            address: format!("{host}:5432"),
            url,
        }))
    }
}

/// Fails the test when it is asked.
struct Nobody;

impl Shares for Nobody {
    fn join(&self, _who: Who<'_>, container: &str) -> Result<Option<Joined>, String> {
        panic!("the shape pass asked about {container}")
    }
}

const NAMES: &str = "stack = \"market\"\ndefaults {\n  names = true\n}\n";

const USES: &str = r#"use "db" {
  container = "postgres"
}
use "valkey" {}
app "api" {
  run = "api"
  env = { DATABASE_URL = use.db.url, CACHE = use.valkey.address }
}
"#;

fn env(cfg: &Config, name: &str) -> std::collections::BTreeMap<String, String> {
    let i = cfg.instance(name).unwrap();
    i.command()
        .map(|c| c.env.clone())
        .or_else(|| i.container().map(|c| c.env.clone()))
        .unwrap()
}

#[test]
fn it_names_a_container_or_takes_its_own_label() {
    let cfg = World::new().shape(USES, &Nobody).unwrap();
    let (db, valkey) = (cfg.instance("db").unwrap(), cfg.instance("valkey").unwrap());
    assert_eq!(db.kind(), Kind::Use);
    assert_eq!(db.uses(), Some("postgres"));
    assert_eq!(valkey.uses(), Some("valkey"));
    assert_eq!((db.port, db.enabled), (0, true));
    assert!(!cfg.shared);
}

#[test]
fn the_container_may_come_from_a_variable() {
    let src =
        "variable \"which\" {\n  default = \"pg18\"\n}\nuse \"db\" {\n  container = var.which\n}\n";
    let cfg = World::new().shape(src, &Nobody).unwrap();
    assert_eq!(cfg.instance("db").unwrap().uses(), Some("pg18"));
}

#[test]
fn the_shape_pass_asks_nobody_and_the_full_load_asks_once_for_each() {
    let w = World::new();
    let cfg = w.shape(USES, &Nobody).unwrap();
    assert_eq!(env(&cfg, "api")["DATABASE_URL"], "use.db.url");
    assert_eq!(env(&cfg, "api")["CACHE"], "127.0.0.1:0");

    let shares = Recording::default();
    let cfg = w.load(&format!("{NAMES}{USES}"), &shares).unwrap();
    assert_eq!(
        *shares.asked.lock().unwrap(),
        [
            "market in market names=true: postgres",
            "market in market names=true: valkey"
        ]
    );
    assert_eq!(
        env(&cfg, "api")["DATABASE_URL"],
        "postgres://market:0f3c@postgres.shared.doze:5432/market"
    );
    assert_eq!(env(&cfg, "api")["CACHE"], "valkey.shared.doze:5432");
    assert!(cfg.warnings.is_empty(), "{:?}", cfg.warnings);
}

#[test]
fn reading_it_is_a_dependency_of_a_block_in_the_vm_too() {
    let src = format!(
        "{USES}container \"web\" {{\n  image = \"web\"\n  env   = {{ URL = use.db.url }}\n}}\ntask \"seed\" {{\n  run   = \"seed\"\n  after = [use.db]\n}}\n"
    );
    let w = World::new();
    let shares = Recording::default();
    let cfg = w.load(&src, &shares).unwrap();
    for (name, wants) in [
        ("api", vec!["db", "valkey"]),
        ("web", vec!["db"]),
        ("seed", vec!["db"]),
    ] {
        let deps: Vec<_> = cfg
            .instance(name)
            .unwrap()
            .deps
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(deps, wants, "{name}");
    }
    // Names off: a loopback address, which is the container's own inside the VM.
    assert_eq!(
        env(&cfg, "web")["URL"],
        "postgres://market:0f3c@host.docker.internal:5432/market"
    );
    let linux = warnings_on(&cfg, EngineHost::Linux);
    assert!(linux.iter().any(|m| m.contains("use \"db\"")), "{linux:?}");
    assert!(warnings_on(&cfg, EngineHost::Mac).is_empty());

    // Names on: the doze name, which reads the same in the VM.
    let cfg = w.load(&format!("{NAMES}{src}"), &shares).unwrap();
    assert_eq!(
        env(&cfg, "web")["URL"],
        "postgres://market:0f3c@postgres.shared.doze:5432/market"
    );
}

#[test]
fn nothing_of_it_runs_here() {
    let cfg = World::new().load(USES, &Recording::default()).unwrap();
    let i = cfg.instance("db").unwrap();
    assert_eq!(
        doze_config::instance_addr(i, &doze_config::NoModules).unwrap(),
        ""
    );
    assert!(i.domains.is_empty());
}

#[test]
fn an_output_that_reads_its_url_is_sensitive() {
    let src = format!(
        "{USES}output \"url\" {{\n  value = use.db.url\n}}\noutput \"all\" {{\n  value = use.db\n}}\noutput \"at\" {{\n  value = use.db.address\n}}\n"
    );
    let cfg = World::new().load(&src, &Recording::default()).unwrap();
    for (name, value) in [
        ("by_key", "use.db[\"url\"]"),
        ("by_name", "use[\"db\"].url"),
        ("each", "join(\",\", [for u in use : u.url])"),
        ("splat", "jsonencode(values(use)[*].url)"),
    ] {
        let src = format!("{USES}output \"{name}\" {{\n  value = {value}\n}}\n");
        let cfg = World::new().load(&src, &Recording::default()).unwrap();
        let o = &cfg.outputs[name];
        assert!(
            o.sensitive && o.value.contains("0f3c"),
            "{name}: {}",
            o.value
        );
    }
    assert!(cfg.outputs["url"].sensitive);
    assert!(cfg.outputs["all"].sensitive);
    assert!(!cfg.outputs["at"].sensitive);
}

#[test]
fn what_it_refuses_and_where() {
    let w = World::new();
    let file = w.shared_file();
    for (src, want) in [
        (
            "use \"db\" {\n  container = \"postgres\"\n  image = \"postgres:18\"\n}\n",
            format!("3:3 | use \"db\" takes container and nothing else | image, port and the rest are set in {file}"),
        ),
        (
            "use \"db\" {\n  volume \"x\" {}\n}\n",
            format!("2:3 | use \"db\" takes container and nothing else | image, port and the rest are set in {file}"),
        ),
        (
            "use \"db\" {\n  count = 2\n}\n",
            format!("2:3 | use \"db\" takes container and nothing else | image, port and the rest are set in {file}"),
        ),
        (
            "use \"db\" {\n  container = \" \"\n}\n",
            "2:3 | use \"db\": container is empty | name a container of the shared stack, or leave it out for the one called \"db\"".into(),
        ),
        (
            "use \"db\" {}\ncontainer \"db\" {\n  image = \"x\"\n}\n",
            "1:1 | use \"db\": the name \"db\" is already taken | first declared at doze.hcl:2,1-15 — names are unique across a stack, whatever the kind".into(),
        ),
        (
            "use \"db\" {}\nuse \"db\" {}\n",
            "2:1 | use \"db\": the name \"db\" is already taken | first declared at doze.hcl:1,1-9 — names are unique across a stack, whatever the kind".into(),
        ),
        (
            "use \"db\" {}\napp \"db\" {\n  run = \"x\"\n}\n",
            "1:1 | use \"db\": the name \"db\" is already taken | first declared at doze.hcl:2,1-9 — names are unique across a stack, whatever the kind".into(),
        ),
    ] {
        for shape in [true, false] {
            let r = if shape { w.shape(src, &Nobody) } else { w.load(src, &NoShares) };
            assert_eq!(said(&r.unwrap_err()), want, "{src}");
        }
    }
}

/// The old spelling (`use postgres "db"`) has a hint of its own.
#[test]
fn a_second_label_is_the_containers_name() {
    let e = World::new()
        .shape("use postgres \"db\" {}\n", &Nobody)
        .unwrap_err();
    let said = said(&e);
    assert!(said.contains("`use` takes one label"), "{said}");
    assert!(said.contains("use \"db\" { container = "), "{said}");
}

/// Nobody has answered for the url yet: what takes it apart is no mistake, in lint or in the shape pass.
#[test]
fn an_expression_over_the_url_loads_before_it_is_known() {
    let src = r#"use "db" {}
app "api" {
  run   = "api ${split("/", use.db.url)[3]}"
  port  = 80
  ready = http("/${split("/", use.db.url)[3]}")
  env   = {
    NAME = split("/", use.db.url)[3]
    PART = "db-${regex("[a-z]+$", use.db.url)}-x"
    SIDE = split("@", use.db.url)[1] == "x" ? "a" : "b"
  }
}
container "web" {
  image   = "web:1"
  command = ["serve", split("/", use.db.url)[3]]
  env     = { NAME = upper(split("/", use.db.url)[3]) }
}
module postgres "own" {
  version = 16
  owner   = split("/", use.db.url)[3]
}
output "name" {
  value = split("/", use.db.url)[3]
}
"#;
    let w = World::new().with_shared("container \"db\" {}\n");
    for cfg in [
        w.shape(src, &Nobody).unwrap(),
        w.load(src, &NoShares).unwrap(),
    ] {
        let api = env(&cfg, "api");
        assert_eq!(api["NAME"], "split(\"/\", use.db.url)[3]");
        assert!(api["PART"].starts_with("db-${regex("), "{api:?}");
        let run = &cfg.instance("api").unwrap().command().unwrap().run;
        assert_eq!(run, "api ${split(\"/\", use.db.url)[3]}");
        assert!(cfg.warnings.is_empty(), "{:?}", cfg.warnings);
    }
    let cfg = w.load(src, &Recording::default()).unwrap();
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
    let cfg = World::new()
        .load(&format!("{NAMES}{USES}"), &Recording::default())
        .unwrap();
    assert_eq!(cfg.instance("api").unwrap().deps.len(), 2);
    let planner = |_: &doze_config::Instance| -> std::sync::Arc<dyn doze_engine::Planner> {
        panic!("nothing to plan")
    };
    let w = Wiring {
        planner: &planner,
        outside: &|_| None,
        extra_env: std::collections::BTreeMap::new(),
        fetch: None,
    };
    let stack = to_stack(&cfg, &w);
    let names: Vec<_> = stack.services.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["api"]);
    assert!(stack.services[0].needs.is_empty());

    let asks = |i: &doze_config::Instance| -> Option<std::sync::Arc<dyn Outside>> {
        i.uses().map(|c| std::sync::Arc::new(Asked(c.into())) as _)
    };
    let stack = to_stack(
        &cfg,
        &Wiring {
            outside: &asks,
            ..w
        },
    );
    let api = stack.service("api").unwrap();
    let needs: Vec<_> = api.needs.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(needs.len(), 2, "{needs:?}");
    for n in needs {
        let kind = &stack.service(n).unwrap().kind;
        assert!(
            matches!(kind, doze_engine::stack::Kind::Outside(_)),
            "{n}: {kind:?}"
        );
    }

    // `my_db` and `my-db` would both publish my-db.market.doze, were one of them not a `use`.
    let two = |kind: &str| {
        let src = format!("{NAMES}{kind} \"my_db\" {{}}\napp \"my-db\" {{\n  run = \"x\"\n}}\n");
        World::new().load(&src, &Recording::default())
    };
    two("use").unwrap();
    let src = format!(
        "{NAMES}app \"my_db\" {{\n  run = \"x\"\n}}\napp \"my-db\" {{\n  run = \"x\"\n}}\n"
    );
    let e = World::new().load(&src, &NoShares).unwrap_err().to_string();
    assert!(e.contains("domain conflict"), "{e}");
}

#[test]
fn it_has_no_place_in_the_shared_stack() {
    let e = World::new()
        .load_shared("stack = \"shared\"\nuse \"db\" {\n  container = \"postgres\"\n}\n")
        .unwrap_err();
    assert_eq!(
        said(&e),
        "2:1 | use \"db\": the shared stack's containers are its own | write container.postgres.address instead"
    );
}

#[test]
fn what_the_shared_stack_refuses_is_said_at_the_block() {
    let shares = Recording {
        refuse: "the shared stack is not running",
        ..Recording::default()
    };
    let e = World::new().load(USES, &shares).unwrap_err();
    assert_eq!(
        said(&e),
        "1:1 | use \"db\": the shared stack is not running | "
    );
}

#[test]
fn a_container_with_no_url_is_refused_where_the_url_is_read() {
    let w = World::new();
    let shares = Recording {
        no_url: true,
        ..Recording::default()
    };
    let wants = format!(
        "use.db.url: the shared container \"postgres\" has no url | add per_stack {{ url = \"…\" }} to it in {}, or read use.db.address",
        w.shared_file()
    );
    assert_eq!(
        said(&w.load(USES, &shares).unwrap_err()),
        format!("7:26 | {wants}")
    );
    let output = "use \"db\" {\n  container = \"postgres\"\n}\noutput \"url\" {\n  value = \"${use.db.url}\"\n}\n";
    assert_eq!(
        said(&w.load(output, &shares).unwrap_err()),
        format!("5:14 | {wants}")
    );
    // The address alone needs none.
    let address =
        "use \"db\" {}\napp \"api\" {\n  run = \"x\"\n  env = { A = use.db.address }\n}\n";
    w.load(address, &shares).unwrap();
}

#[test]
fn with_nobody_to_ask_a_container_this_machine_lacks_is_a_warning() {
    const DB: &str = "use \"db\" {\n  container = \"postgres\"\n}\n";
    let none = World::new();
    let warned = |w: &World| -> Vec<String> {
        let (full, shape) = (
            w.load(DB, &NoShares).unwrap(),
            w.shape(DB, &Nobody).unwrap(),
        );
        assert_eq!(full.warnings, shape.warnings);
        full.warnings
    };
    let said = warned(&none);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].ends_with(&format!(
            "use \"db\": there is no shared container \"postgres\". Add it to {}. The shared stack has no containers yet",
            none.shared_file()
        )),
        "{said:?}"
    );
    assert!(said[0].contains("doze.hcl:1"), "{said:?}");

    let other =
        World::new().with_shared("container \"valkey\" {}\ncontainer \"pg\" {\n  count = 2\n}\n");
    let said = warned(&other);
    assert!(
        said[0].ends_with("or name one of: valkey, pg_<number>"),
        "{said:?}"
    );

    // Declared, stamped by a count, or in a file that does not read: nothing to say.
    for (hcl, name) in [
        ("container \"postgres\" {}\n", "postgres"),
        ("container \"pg\" {\n  count = 2\n}\n", "pg_1"),
        ("container \"pg\" {", "postgres"),
    ] {
        let w = World::new().with_shared(hcl);
        let src = format!("use \"db\" {{\n  container = \"{name}\"\n}}\n");
        assert_eq!(
            w.load(&src, &NoShares).unwrap().warnings,
            Vec::<String>::new(),
            "{hcl}"
        );
    }
}

/// `doze up --shared` loads the folder: every `*.hcl` in it, an override too.
#[test]
fn every_file_of_the_shared_folder_is_read() {
    let w = World::new().with_shared("container \"valkey\" {}\n");
    std::fs::write(w.shared().join("pg.hcl"), "container \"postgres\" {}\n").unwrap();
    let warned = |name: &str| {
        let src = format!("use \"db\" {{\n  container = \"{name}\"\n}}\n");
        w.load(&src, &NoShares).unwrap().warnings
    };
    assert_eq!(warned("postgres"), Vec::<String>::new());
    let said = warned("mysql");
    assert!(
        said[0].contains("postgres") && said[0].contains("valkey"),
        "{said:?}"
    );
}

/// The shared stack is one per machine: a project's own `home` does not move it.
#[test]
fn a_projects_own_home_does_not_move_the_shared_stack() {
    let w = World::new().with_shared("container \"postgres\" {}\n");
    let own = "home = \"own\"\n";
    let src = format!("{own}use \"db\" {{\n  container = \"postgres\"\n}}\n");
    let cfg = w.load(&src, &NoShares).unwrap();
    assert!(cfg.home.ends_with("own"), "{}", cfg.home);
    assert_eq!(cfg.shared_dir(), w.shared());
    assert!(cfg.warnings.is_empty(), "{:?}", cfg.warnings);
    let src = format!("{own}use \"db\" {{\n  image = \"x\"\n}}\n");
    let e = said(&w.load(&src, &NoShares).unwrap_err());
    assert!(e.contains(&w.shared_file()), "{e}");
}

#[test]
fn a_recipe_is_offered_where_doze_has_one() {
    struct Recipes;
    impl Shares for Recipes {
        fn join(&self, _: Who<'_>, _: &str) -> Result<Option<Joined>, String> {
            Ok(None)
        }
        fn has_recipe(&self, container: &str) -> bool {
            container == "postgres"
        }
    }
    let cfg = World::new()
        .shape("use \"db\" {\n  container = \"postgres\"\n}\n", &Recipes)
        .unwrap();
    assert!(
        cfg.warnings[0].ends_with(
            "use \"db\": this machine has no shared container \"postgres\" yet; doze up adds it from doze's recipe"
        ),
        "{:?}",
        cfg.warnings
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
