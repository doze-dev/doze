//! `shared = true` on a container (`src/shared.rs`): its name, what may stand beside it, what its references read in
//! each pass, who is asked for what, and what each answer comes to.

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
use doze_config::{
    Answer, Config, Differs, Joined, Kind, Named, NoShares, SharedContainer, Shares, Who,
};
use doze_engine::outside::{Outside, Ready, Unready};
use std::collections::BTreeMap;
use std::sync::Mutex;
use world::{World, said};

/// Answers, and keeps what it was asked.
struct Recording {
    asked: Mutex<Vec<String>>,
    answer: Answer,
}

impl Recording {
    fn says(answer: Answer) -> Recording {
        Recording {
            asked: Mutex::default(),
            answer,
        }
    }

    /// It is there, at `address`.
    fn at(address: &str) -> Recording {
        Recording::says(Answer::Ready(Joined {
            address: address.into(),
            ports: BTreeMap::new(),
            data: "d1".into(),
        }))
    }
}

impl Shares for Recording {
    fn join(&self, who: Who<'_>, named: Named<'_>, shared: &SharedContainer) -> Answer {
        let folder = std::path::Path::new(who.dir).file_name().unwrap();
        self.asked.lock().unwrap().push(format!(
            "{} in {} names={}: {} at {:?}: {} {}",
            who.stack,
            folder.display(),
            who.names,
            named.block,
            named.host,
            shared.name,
            shared.settings.image()
        ));
        self.answer.clone()
    }
}

/// Fails the test when it is asked for a container.
struct Nobody;

impl Shares for Nobody {
    fn join(&self, _who: Who<'_>, _named: Named<'_>, shared: &SharedContainer) -> Answer {
        panic!("somebody was asked for {}", shared.name)
    }
}

const NAMES: &str = "stack = \"market\"\ndefaults {\n  names = true\n}\n";

const DB: &str = "container \"db\" {\n  image  = \"postgres:18\"\n  shared = true\n  port   = 5432\n  env    = { POSTGRES_PASSWORD = \"hunter2x\" }\n  url    = \"postgres://postgres:hunter2x@$HOST:$PORT/market\"\n}\n";

const API: &str = "app \"api\" {\n  run = \"api\"\n  env = { DATABASE_URL = container.db.url, AT = container.db.address }\n}\n";

const OWN: &str = "or leave shared out, and the container is this project's own";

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

/// `DB` with `line` at its end, which is line 7.
fn plus(line: &str) -> String {
    format!("{}  {line}\n}}\n", DB.strip_suffix("}\n").unwrap())
}

fn name_in(src: &str) -> String {
    let cfg = World::new().shape(src, &Nobody).unwrap();
    cfg.instance("db").unwrap().shared().unwrap().name.clone()
}

#[test]
fn it_is_a_container_this_stack_does_not_run() {
    let cfg = World::new().shape(DB, &Nobody).unwrap();
    let db = cfg.instance("db").unwrap();
    assert_eq!((db.kind(), db.enabled, db.port), (Kind::Container, true, 0));
    let shared = db.shared().unwrap();
    assert_eq!(
        (shared.name.as_str(), shared.settings.image()),
        ("postgres-18", "postgres:18")
    );
    assert!(db.container().is_none(), "nothing here runs it");
    assert_eq!(db.run_shown(), "postgres:18");
    assert_eq!(
        doze_config::instance_addr(db, &doze_config::NoModules).unwrap(),
        ""
    );
    assert!(cfg.warnings.is_empty(), "{:?}", cfg.warnings);
}

#[test]
fn its_name_is_made_from_the_image_unless_it_is_written() {
    assert_eq!(name_in(DB), "postgres-18");
    assert_eq!(name_in(&plus("shared_name = \"analytics\"")), "analytics");
    assert_eq!(name_in(&plus("shared_name = null")), "postgres-18");
    let digest = format!("postgres@sha256:{}", "ab".repeat(32));
    let src = DB.replace("postgres:18", &digest);
    assert_eq!(
        refused(&src),
        format!(
            "2:3 | container \"db\": \"{digest}\" makes no name to share the container under | write one: shared_name = \"<name>\""
        )
    );
    let named = src.replace("shared = true", "shared = true\n  shared_name = \"pg\"");
    assert_eq!(name_in(&named), "pg");
    for bad in ["", "Analytics", "-a", "a_b"] {
        let e = refused(&plus(&format!("shared_name = \"{bad}\"")));
        assert!(
            e.starts_with(&format!(
                "7:3 | container \"db\": shared_name = \"{bad}\" is not a name for a shared container: want a–z, 0–9 and -"
            )),
            "{e}"
        );
    }
}

#[test]
fn each_of_the_two_attributes_has_one_type() {
    assert_eq!(
        refused(&DB.replace("= true", "= \"analytics\"")),
        "3:3 | container \"db\": shared is true or false, not a name | write shared = true, and shared_name = \"analytics\" beside it"
    );
    assert_eq!(
        refused(&plus("shared_name = true")),
        "7:3 | container \"db\": shared_name is a text | write it in quotes, as in shared_name = \"analytics\""
    );
    assert!(refused(&DB.replace("= true", "= [1]")).starts_with("3:"));
    let alone = "7:3 | container \"db\": shared_name names a shared container, and this one is not shared | add shared = true, or take shared_name out";
    let named = plus("shared_name = \"analytics\"");
    assert_eq!(refused(&named.replace("= true", "= false")), alone);
    assert_eq!(
        refused(&named.replace("  shared = true\n", "")),
        alone.replace("7:3", "6:3")
    );
    // Only a container has them.
    for word in ["shared = true", "shared_name = \"a\""] {
        let e = refused(&format!("service \"db\" {{\n  run = \"x\"\n  {word}\n}}\n"));
        assert!(e.starts_with("3:3 | Unsupported argument"), "{e}");
    }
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
fn what_is_this_projects_alone_has_no_place_in_it() {
    const ONE: &str =
        "a name is one container: write a block for each, with a shared_name of its own";
    const BUILD: &str = "doze builds no image: build it, and write its name as the image";
    for (line, word, why) in [
        ("count = 2", "count", ONE),
        ("for_each = [\"a\"]", "for_each", ONE),
        (
            "enabled = false",
            "enabled",
            "another project may be using it, so this one cannot turn it off: take the block out to do without it",
        ),
        (
            "after = []",
            "after",
            "it starts for whichever project wants it first, so it cannot wait for a block of this one",
        ),
        ("build = \".\"", "build", BUILD),
        ("build {}", "build", BUILD),
    ] {
        assert_eq!(
            refused(&plus(line)),
            format!(
                "7:3 | container \"db\": {word} has no place beside shared = true | {why}; {OWN}"
            )
        );
    }
    // From an override file too.
    let w = World::new();
    let file = w.project().join("mine.override.doze.hcl");
    std::fs::write(&file, "container \"db\" {\n  enabled = true\n}\n").unwrap();
    let e = w.load(DB, &Nobody).unwrap_err();
    assert!(
        said(&e).starts_with("2:3 | container \"db\": enabled"),
        "{e:?}"
    );
    assert!(e.text.contains("mine.override.doze.hcl"), "{}", e.text);
}

#[test]
fn it_reads_no_other_block() {
    let others = "app \"api\" {\n  run = \"x\"\n  port = 1\n}\n";
    for (line, at, read) in [
        ("user = app.api.host", "7:10", "app.api"),
        ("workdir = \"/${module.x.port}\"", "7:17", "module.x"),
        ("user = container.db.host", "7:10", "container.db"),
        ("user = jsonencode(service)", "7:21", "service"),
        ("volume \"d\" { path = task.t.name }", "7:23", "task.t"),
    ] {
        assert_eq!(
            refused(&format!("{}{others}", plus(line))),
            format!(
                "{at} | container \"db\": a shared container cannot read {read} | it is one container for every project that uses it, and another project has no such block: write the value itself, or a variable; {OWN}"
            )
        );
    }
    // A variable, a local and the environment are no block.
    let src = format!(
        "variable \"tz\" {{\n  default = \"UTC\"\n}}\nlocals {{\n  who = \"postgres\"\n}}\n{}",
        plus("user = local.who\n  workdir = \"/${var.tz}${env(\"DOZE_NO_SUCH\", \"\")}\"")
    );
    World::new().shape(&src, &Nobody).unwrap();
}

#[test]
fn a_folder_of_the_project_is_not_mounted_in_it() {
    for source in ["./seed", "seed", "../seed"] {
        assert_eq!(
            refused(&plus(&format!(
                "mount {{\n    source = \"{source}\"\n    path = \"/seed\"\n  }}"
            ))),
            format!(
                "7:3 | container \"db\": mount: \"{source}\" is a folder of this project | another project that uses the shared container has another folder: write the whole path, or use a volume"
            )
        );
    }
    let whole = std::env::temp_dir()
        .display()
        .to_string()
        .replace('\\', "/");
    let src = plus(&format!(
        "mount {{\n    source = \"{whole}\"\n    path = \"/seed\"\n  }}\n  volume \"data\" {{ path = \"/data\" }}"
    ));
    World::new().shape(&src, &Nobody).unwrap();
}

/// What an ordinary container is refused for, a shared one is too, in the same words.
#[test]
fn the_rest_is_read_as_an_ordinary_containers() {
    for (from, to) in [
        ("port   = 5432", "port = 70000"),
        ("url ", "nonsense = 1\n  url "),
        ("url ", "run = \"x\"\n  url "),
        ("url ", "domains = [\"a.test\"]\n  url "),
        ("url ", "ready = http(\"x\")\n  url "),
        ("url ", "volume \"d\" { path = \"d\" }\n  url "),
        ("$HOST", "$NOWHERE"),
        ("port   = 5432", "host_port = 1"),
    ] {
        let shared = DB.replacen(from, to, 1);
        assert_ne!(shared, DB, "{from}");
        let own = shared.replace("shared = true", "");
        assert_eq!(refused(&shared), refused(&own), "{to}");
    }
    assert_eq!(
        refused("container \"db\" {\n  shared = true\n}\n"),
        "1:1 | container \"db\": shared = true needs an image | say what it runs, as in image = \"postgres:18\""
    );
}

#[test]
fn an_edit_to_a_setting_is_an_edit_to_the_block() {
    let w = World::new();
    let print = |src: &str| w.shape(src, &Nobody).unwrap().block_fingerprints()["db"].clone();
    let then = print(DB);
    let same = DB.replace("postgres:18", "docker.io/library/postgres:18");
    assert!(print(&same).runs_as(&then));
    for (from, to) in [
        (
            "{ POSTGRES_PASSWORD = \"hunter2x\"",
            "{ POSTGRES_PASSWORD = \"other\"",
        ),
        ("postgres:18", "postgres:18.3"),
        ("port   = 5432", "port = 5432\n  shared_name = \"x\""),
        ("  shared = true\n", ""),
    ] {
        assert!(!print(&DB.replace(from, to)).runs_as(&then), "{to}");
    }
    // Its url is how this project's clients reach it, and no setting.
    let url = print(&DB.replace("/market", "/other"));
    assert!(url.runs_as(&then) && url != then);
}

#[test]
fn the_shape_pass_asks_nobody_and_the_full_load_asks_for_each() {
    let w = World::new();
    let named = DB
        .replace("\"db\"", "\"reports\"")
        .replace("= true", "= true\n  shared_name = \"analytics\"");
    let src = format!("{NAMES}{DB}{named}{API}");
    let cfg = w.shape(&src, &Nobody).unwrap();
    assert_eq!(
        env(&cfg, "api")["DATABASE_URL"],
        "postgres://postgres:hunter2x@db.market.doze:5432/market"
    );
    assert_eq!(env(&cfg, "api")["AT"], "db.market.doze:5432");

    let shares = Recording::at("elsewhere.shared.doze:5432");
    let cfg = w.load(&src, &shares).unwrap();
    assert_eq!(
        *shares.asked.lock().unwrap(),
        [
            "market in market names=true: db at \"db.market.doze\": postgres-18 postgres:18",
            "market in market names=true: reports at \"reports.market.doze\": analytics postgres:18"
        ]
    );
    assert_eq!(env(&cfg, "api")["AT"], "elsewhere.shared.doze:5432");
    assert!(cfg.warnings.is_empty(), "{:?}", cfg.warnings);
}

/// The name a block of the stack `stack` asks for: its own in the stack, when that is a name and no other block's.
#[test]
fn a_block_has_a_name_of_its_own_in_the_stack_where_there_can_be_one() {
    let long = "a".repeat(64);
    let w = World::new();
    for (stack, block, more, want) in [
        ("market", "db", "", "db.market.doze"),
        ("Market", "My_DB", "", "my-db.market.doze"),
        // It is no part of a host name, or too long for one.
        ("market", "__", "", ""),
        ("market", &long, "", ""),
        (&long, "db", "", ""),
        // It would be the name of all, and nobody is asked for that before the stack's name is refused.
        ("shared", "postgres-18", "", ""),
        // Another block has the same.
        ("market", "my_db", "app \"my-db\" {\n  run = \"x\"\n}\n", ""),
    ] {
        let src = format!(
            "stack = \"{stack}\"\ndefaults {{\n  names = true\n}}\n{}{more}",
            DB.replace("\"db\"", &format!("\"{block}\""))
        );
        let shares = Recording::at("postgres-18.shared.doze:5432");
        let read = w.load(&src, &shares);
        let asked = shares.asked.lock().unwrap().concat();
        assert!(asked.contains(&format!(" at {want:?}:")), "{asked}");
        if stack == "shared" {
            assert!(read.is_err());
            continue;
        }
        // Nobody to ask: a stopped stack says the same name, or the common one.
        let cfg = w.load(&src, &NoShares).unwrap();
        let host = if want.is_empty() {
            "postgres-18.shared.doze"
        } else {
            want
        };
        let declared = cfg.containers.iter().find(|c| c.name == block).unwrap();
        assert_eq!(declared.address, format!("{host}:5432"));
    }
    // With names off there is none.
    let shares = Recording::at("127.0.0.1:5432");
    w.load(DB, &shares).unwrap();
    assert!(shares.asked.lock().unwrap().concat().contains(" at \"\":"));
}

#[test]
fn its_references_read_as_any_containers() {
    let w = World::new();
    let read = |names: &str, at: &str, what: &str| {
        let src = format!("{names}{DB}app \"a\" {{\n  run = \"x\"\n  env = {{ A = {what} }}\n}}\n");
        w.load(&src, &Recording::at(at))
    };
    for (what, on, off) in [
        ("container.db.name", "db", "db"),
        ("container.db.host", "postgres-18.shared.doze", "127.0.0.1"),
        // Another shared container has the image's own port.
        ("container.db.port", "5432", "40123"),
        (
            "container.db.address",
            "postgres-18.shared.doze:5432",
            "127.0.0.1:40123",
        ),
        (
            "container.db.url",
            "postgres://postgres:hunter2x@postgres-18.shared.doze:5432/market",
            "postgres://postgres:hunter2x@127.0.0.1:40123/market",
        ),
    ] {
        let cfg = read(NAMES, "postgres-18.shared.doze:5432", what).unwrap();
        assert_eq!(env(&cfg, "a")["A"], on, "{what}");
        let cfg = read("", "127.0.0.1:40123", what).unwrap();
        assert_eq!(env(&cfg, "a")["A"], off, "{what}");
    }
    // Its data is in no folder of this stack.
    let e = said(&read("", "127.0.0.1:1", "container.db.data").unwrap_err());
    assert!(e.contains("Unsupported attribute"), "{e}");
    // Without a url of its own it is http, and without a port it has none, as for any container.
    let web = "container \"db\" {\n  image = \"web:1\"\n  shared = true\n  port = 80\n}\n";
    let cfg = w.shape(&format!("{web}{API}"), &Nobody).unwrap();
    assert_eq!(env(&cfg, "api")["DATABASE_URL"], "http://127.0.0.1:80");
    let portless = format!("{}{API}", web.replace("  port = 80\n", ""));
    let e = said(&w.load(&portless, &NoShares).unwrap_err());
    assert!(
        e.contains("container \"db\" has no port, so it has no url"),
        "{e}"
    );
}

#[test]
fn reading_it_is_a_dependency_of_a_block_in_the_vm_too() {
    let src = format!(
        "{DB}{API}container \"web\" {{\n  image = \"web\"\n  env   = {{ URL = container.db.url }}\n}}\ntask \"seed\" {{\n  run   = \"seed\"\n  after = [container.db]\n}}\n"
    );
    let cfg = World::new().load(&src, &NoShares).unwrap();
    for name in ["api", "web", "seed"] {
        let deps = &cfg.instance(name).unwrap().deps;
        let deps: Vec<_> = deps.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(deps, ["db"], "{name}");
    }
    // Names off: a loopback address, which is the container's own inside the VM.
    assert_eq!(
        env(&cfg, "web")["URL"],
        "postgres://postgres:hunter2x@host.docker.internal:5432/market"
    );
    let linux = warnings_on(&cfg, EngineHost::Linux);
    assert!(
        linux
            .iter()
            .any(|m| m.contains("reads container \"db\"'s address")),
        "{linux:?}"
    );
    assert!(warnings_on(&cfg, EngineHost::Mac).is_empty());
}

/// Two blocks of one name are one container.
#[test]
fn two_blocks_of_one_name_have_the_same_settings() {
    let twin = DB.replace("\"db\"", "\"twin\"");
    let same = twin.replace("/market", "/other");
    World::new().shape(&format!("{DB}{same}"), &Nobody).unwrap();
    let other = twin.replace("PASSWORD = \"hunter2x\"", "PASSWORD = \"hunter3x\"");
    assert_eq!(
        refused(&format!("{DB}{other}")),
        "8:1 | container \"twin\": container \"db\" uses the shared container \"postgres-18\" with other settings: POSTGRES_PASSWORD differs | write the settings as container \"db\" has them, or give this one a name of its own, as in shared_name = \"market-postgres-18\""
    );
}

#[test]
fn why_it_cannot_be_had_is_said_at_the_block() {
    let refuse = |answer| {
        let e = World::new().load(DB, &Recording::says(answer)).unwrap_err();
        assert!(!format!("{e} {e:?}").contains("hunter2x"), "{e:?}");
        said(&e)
    };
    assert_eq!(
        refuse(Answer::NotAvailable("its container is not running".into())),
        "1:1 | container \"db\": its container is not running | "
    );
    let differs = |projects: &[&str], settings: &[&str]| {
        let owned = |all: &[&str]| all.iter().map(ToString::to_string).collect();
        Answer::Differs(Differs {
            projects: owned(projects),
            settings: owned(settings),
            unwritten: Vec::new(),
            unseen: Vec::new(),
        })
    };
    assert_eq!(
        refuse(differs(&["market"], &["POSTGRES_PASSWORD"])),
        "1:1 | container \"db\": market uses the shared container \"postgres-18\" with other settings: POSTGRES_PASSWORD differs | write the settings as market has them, or give this one a name of its own, as in shared_name = \"market-postgres-18\""
    );
    assert_eq!(
        refuse(differs(&["blog", "market", "shop"], &["image", "port"])),
        "1:1 | container \"db\": blog, market and shop use the shared container \"postgres-18\" with other settings: image and port differ | write the settings as they have them, or give this one a name of its own, as in shared_name = \"market-postgres-18\""
    );
}

/// A secret in it is one as in any container.
#[test]
fn a_secret_it_reads_stays_one() {
    let db = DB
        .replace("\"hunter2x\"", "var.pw")
        .replace(":hunter2x@", ":${var.pw}@");
    let src = format!(
        "variable \"pw\" {{\n  default   = \"hunter2x\"\n  sensitive = true\n}}\n{db}output \"o\" {{\n  value = container.db.url\n}}\noutput \"at\" {{\n  value = container.db.address\n}}\n"
    );
    let cfg = World::new().load(&src, &NoShares).unwrap();
    assert!(cfg.outputs["o"].sensitive && !cfg.outputs["at"].sensitive);
    let db = cfg.instance("db").unwrap();
    assert_eq!(
        db.url_shown("a:1").unwrap(),
        "postgres://postgres:${var.pw}@a:1/market"
    );
    assert!(!format!("{:?}", db.shared()).contains("hunter2x"));
}

#[test]
fn an_env_file_that_is_not_there_is_warned_of() {
    let w = World::new();
    let src = plus("env_file = \"db.env\"");
    let without = w.load(&src, &NoShares).unwrap();
    let said = without.warnings.join("\n");
    assert!(
        said.contains("container \"db\": env_file") && said.contains("does not exist"),
        "{said}"
    );
    std::fs::write(w.project().join("db.env"), "POSTGRES_USER=me\n").unwrap();
    let with = w.load(&src, &NoShares).unwrap();
    assert!(with.warnings.is_empty(), "{:?}", with.warnings);
    let settings = |c: &Config| c.instance("db").unwrap().shared().unwrap().settings.clone();
    assert_eq!(
        settings(&with).differs(&settings(&without)),
        ["POSTGRES_USER"]
    );
}

#[test]
fn its_name_is_one_across_the_stack() {
    let e = refused(&format!("app \"db\" {{\n  run = \"x\"\n}}\n{DB}"));
    assert!(
        e.starts_with("4:1 | container \"db\": the name \"db\" is already taken"),
        "{e}"
    );
}

#[derive(Debug)]
struct Asked(String);

impl Outside for Asked {
    fn ready(&self) -> doze_engine::stack::BoxFuture<'_, Result<Ready, Unready>> {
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
    let cfg = w.load(&format!("{NAMES}{DB}{API}"), &NoShares).unwrap();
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
            .map(|shared| std::sync::Arc::new(Asked(shared.name.clone())) as _)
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
    w.load(&format!("{NAMES}{shared}{other}"), &NoShares)
        .unwrap();
    let own = shared.replace("  shared = true\n", "");
    let e = w
        .load(&format!("{NAMES}{own}{other}"), &NoShares)
        .unwrap_err();
    assert!(e.to_string().contains("domain conflict"), "{e}");
}

#[test]
fn per_stack_and_use_are_no_blocks() {
    let e = refused(
        "container \"db\" {\n  image = \"a\"\n  port = 1\n  per_stack {\n    url = \"a://$HOST\"\n  }\n}\n",
    );
    assert!(e.starts_with("4:3 | Unsupported block type"), "{e}");
    let e = refused("use \"db\" {\n  container = \"postgres\"\n}\n");
    assert!(e.starts_with("1:1 | "), "{e}");
}
