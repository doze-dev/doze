//! The `container` block (difference 15 in `differences.rs`): Go had none, so there is no oracle answer to hold it
//! to. What it decodes to, what it refuses and where, its references both ways, and its place in the shape pass.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;

use doze_config::model::{Condition, Container, Kind};
use doze_config::{Config, Error, Options, load, load_shape};
use std::collections::BTreeMap;
use std::path::PathBuf;
use support::{Fixtures, OracleHost};

/// A throwaway project and home, removed when dropped.
struct Project {
    root: PathBuf,
}

impl Project {
    fn new(name: &str, files: &[(&str, &str)]) -> Project {
        let root = std::env::temp_dir().join(format!(
            "doze-config-container-{}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(root.join("stack")).unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();
        for (n, text) in files {
            std::fs::write(root.join("stack").join(n), text).unwrap();
        }
        Project { root }
    }

    fn load(&self, shape: bool) -> Result<Config, Error> {
        let host = OracleHost {
            home: self.root.join("home"),
            cwd: self.root.join("stack"),
            zone: None,
        };
        let opts = Options {
            host: &host,
            modules: &Fixtures,
            vars: BTreeMap::new(),
            version: "dev".into(),
            shares: &doze_config::NoShares,
        };
        if shape {
            load_shape("doze.hcl", &opts)
        } else {
            load("doze.hcl", &opts)
        }
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn load_src(name: &str, src: &str) -> Result<Config, Error> {
    Project::new(name, &[("doze.hcl", src)]).load(false)
}

fn container<'c>(cfg: &'c Config, name: &str) -> &'c Container {
    cfg.instance(name).and_then(|i| i.container()).unwrap()
}

/// The first diagnostic's summary and detail, or the text.
fn said(e: &Error) -> String {
    e.diags.iter().next().map_or_else(
        || e.text.clone(),
        |d| format!("{} | {}", d.summary, d.detail),
    )
}

const SEARCH: &str = r#"
container "search" {
  image = "getmeili/meilisearch:v1.11"
  port  = 7700
  sleep = "5m"
  env   = { MEILI_ENV = "development" }
  volume "data" { path = "/meili_data" }
  mount {
    source    = "./seed"
    path      = "/seed"
    read_only = true
  }
}

app "catalog" {
  run = "catalog"
  env = { SEARCH_URL = "http://${container.search.address}" }
}
"#;

#[test]
fn the_storyboards_block_loads() {
    let cfg = load_src("search", SEARCH).unwrap();
    let i = cfg.instance("search").unwrap();
    assert_eq!(i.kind(), Kind::Container);
    assert_eq!(i.title(), "container \"search\"");
    assert_eq!(i.port, 7700);
    let c = container(&cfg, "search");
    assert_eq!(c.image, "getmeili/meilisearch:v1.11");
    assert_eq!(c.env["MEILI_ENV"], "development");
    assert!(c.sleep.set && !c.sleep.never);
    assert_eq!(c.sleep.after.as_secs(), 300);
    assert_eq!(c.volumes.len(), 1);
    assert_eq!(
        (c.volumes[0].name.as_str(), c.volumes[0].path.as_str()),
        ("data", "/meili_data")
    );
    // Compared as a path: on Windows the folder is `…\stack\seed`.
    assert!(
        std::path::Path::new(&c.mounts[0].source)
            .ends_with(std::path::Path::new("stack").join("seed")),
        "{}",
        c.mounts[0].source
    );
    assert!(c.mounts[0].read_only);
    assert!(
        c.trust_doze_ca,
        "a stack's container trusts doze's root unless it says not to"
    );
    assert!(c.init, "and has an init, so a sleep stops it cleanly");
    assert_eq!(c.command, None);
    // The app's reference is the container's address, and the app needs it.
    let app = cfg.instance("catalog").unwrap().command().unwrap();
    assert_eq!(app.env["SEARCH_URL"], "http://127.0.0.1:7700");
    let deps = &cfg.instance("catalog").unwrap().deps;
    assert_eq!(deps[0].name, "search");
    assert_eq!(deps[0].condition, Condition::Healthy);
}

#[test]
fn a_container_reads_the_stacks_references_and_waits_with_after() {
    let src = r#"
module recorddb "db" {
  version = 16
}
app "api" {
  run  = "api"
  port = 8080
  env  = { DATABASE_URL = module.db.url }
}
container "worker" {
  image   = "ghcr.io/acme/worker:1"
  env     = { DATABASE_URL = module.db.url, API = app.api.url }
  command = ["worker", "--once"]
  after   = [started(app.api)]
  trust_doze_ca = false
  init = false
}
"#;
    let cfg = load_src("refs", src).unwrap();
    let i = cfg.instance("worker").unwrap();
    let names: Vec<&str> = i.deps.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["db", "api"]);
    assert_eq!(i.deps[1].condition, Condition::Started);
    let c = container(&cfg, "worker");
    // As the container reaches them: from inside the engine's VM, this machine is host.docker.internal.
    assert_eq!(c.env["API"], "http://host.docker.internal:8080");
    let api = cfg.instance("api").unwrap().command().unwrap();
    assert_eq!(
        c.env["DATABASE_URL"],
        doze_config::container_vm::from_vm(&api.env["DATABASE_URL"])
    );
    // On a Mac the engine carries host.docker.internal on to this machine's loopback (doze-containers decision
    // 0022): nothing to say. On Linux it does not, and that is said, once per container, naming what it reads.
    use doze_config::container_vm::{EngineHost, warnings_on};
    assert_eq!(warnings_on(&cfg, EngineHost::Mac), Vec::<String>::new());
    assert_eq!(warnings_on(&cfg, EngineHost::None), Vec::<String>::new());
    let linux = warnings_on(&cfg, EngineHost::Linux);
    assert_eq!(linux.len(), 1, "{linux:?}");
    assert!(
        linux[0].starts_with("container \"worker\" reads module recorddb \"db\"'s address")
            && linux[0].contains("on Linux a container cannot reach the rest of the project"),
        "{linux:?}"
    );
    assert_eq!(
        cfg.warnings
            .iter()
            .any(|w| w.contains("on Linux a container cannot reach the rest of the project")),
        EngineHost::here() == EngineHost::Linux
    );
    assert_eq!(
        c.command.as_deref(),
        Some(&["worker".to_owned(), "--once".to_owned()][..])
    );
    assert!(!c.trust_doze_ca);
    assert!(!c.init);
    assert_eq!(i.port, 0);
}

#[test]
fn with_names_a_container_is_reached_by_its_doze_name() {
    let src = "stack = \"market\"\ndefaults {\n  names = true\n}\ncontainer \"search\" {\n  image = \"m:1\"\n  port = 7700\n}\noutput \"u\" {\n  value = container.search.url\n}\n";
    let cfg = load_src("names", src).unwrap();
    assert_eq!(cfg.outputs["u"].value, "http://search.market.doze:7700");
    // A container reading another instance by name: fine on a Mac (decision 0024), not on Linux, where the name is a
    // 127.0.x.y address of this machine and a container's 127.0.x.y is its own.
    let src = "stack = \"market\"\ndefaults {\n  names = true\n}\napp \"api\" {\n  run = \"api\"\n  port = 8080\n}\ncontainer \"search\" {\n  image = \"m:1\"\n  env = { API = app.api.url }\n}\n";
    let cfg = load_src("names-ref", src).unwrap();
    use doze_config::container_vm::{EngineHost, warnings_on};
    assert!(warnings_on(&cfg, EngineHost::Mac).is_empty());
    assert_eq!(warnings_on(&cfg, EngineHost::Linux).len(), 1);
}

/// A command is run inside the container, so it needs no `port`.
#[test]
fn a_ready_command_is_taken_with_and_without_a_port() {
    for port in ["", "  port = 5432\n"] {
        let src = format!(
            "container \"pg\" {{\n  image = \"postgres:17\"\n{port}  ready = exec(\"pg_isready -h 127.0.0.1\")\n}}\n"
        );
        let cfg = load_src("ready-exec", &src).unwrap();
        let c = cfg.instance("pg").unwrap().container().unwrap().clone();
        let ready = c.ready.unwrap();
        assert_eq!(
            (ready.kind.as_str(), ready.arg.as_str()),
            ("exec", "pg_isready -h 127.0.0.1")
        );
    }
}

/// A block, and what its refusal says.
const REFUSED: &[(&str, &str)] = &[
    (
        "container \"x\" {\n  image = \"a\"\n  ready = exec(\" \")\n}\n",
        "ready = exec(…) needs a non-empty argument",
    ),
    (
        "container \"x\" {\n  port = 80\n}\n",
        "Missing required argument",
    ),
    ("container \"x\" {\n  image = \"\"\n}\n", "want an image"),
    ("container \"x\" {\n  image = \"a b\"\n}\n", "want an image"),
    (
        "container \"x\" {\n  image = \"a\"\n  port = 70000\n}\n",
        "port 70000 is out of range",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  run = \"y\"\n}\n",
        "`run` is not an argument of a container",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  dir = \"y\"\n}\n",
        "`dir` is not an argument of a container",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  domains = [\"x.test\"]\n}\n",
        "a container is reached by its doze name",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  depends_on = []\n}\n",
        "`depends_on` is now `after`",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  sleep = \"soon\"\n}\n",
        "want a duration",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  ready = tcp()\n}\n",
        "needs a `port` to probe",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  command = []\n}\n",
        "leave command out",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  platform = \"amd64\"\n}\n",
        "want \"linux/amd64\"",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  workdir = \"app\"\n}\n",
        "a folder inside the container",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  volume \"d\" { path = \"data\" }\n}\n",
        "not a path inside the container",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  volume \"-d\" { path = \"/d\" }\n}\n",
        "a volume's name is",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  volume \"d\" { path = \"/d\" }\n  volume \"e\" { path = \"/d/\" }\n}\n",
        "is already volume \"d\"'s path",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  volume \"d\" { path = \"/d\" }\n  volume \"d\" { path = \"/e\" }\n}\n",
        "declared twice",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  mount { path = \"/d\" }\n}\n",
        "Missing required argument",
    ),
    (
        "container \"x\" {\n  image = \"a\"\n  bogus = 1\n}\n",
        "Unsupported argument",
    ),
    (
        "app \"x\" {\n  run = \"a\"\n}\ncontainer \"x\" {\n  image = \"a\"\n}\n",
        "the name \"x\" is already taken",
    ),
    (
        "app \"y\" {\n  run = \"a\"\n  env = { U = container.x.url }\n}\ncontainer \"x\" {\n  image = \"a\"\n}\n",
        "has no port, so it has no url",
    ),
];

#[test]
fn what_a_container_block_refuses_is_said_on_its_line() {
    let cases = REFUSED;
    for (i, (src, want)) in cases.iter().enumerate() {
        let e = load_src(&format!("refuse-{i}"), src).unwrap_err();
        assert!(e.is_invalid(), "{src}");
        assert!(
            said(&e).contains(want),
            "{src}\nwant: {want}\ngot:  {}",
            said(&e)
        );
        let d = e.diags.iter().next().unwrap();
        assert!(d.subject.is_some(), "{src}: said with no position");
    }
}

#[test]
fn count_stamps_containers_and_an_override_changes_their_port() {
    let p = Project::new(
        "override",
        &[
            (
                "doze.hcl",
                "container \"w\" {\n  image = \"a:1\"\n  port = 9000\n}\n",
            ),
            (
                "local.override.doze.hcl",
                "container \"w\" {\n  port = 9100\n  sleep = \"never\"\n}\n",
            ),
        ],
    );
    let cfg = p.load(false).unwrap();
    assert_eq!(cfg.instance("w").unwrap().port, 9100);
    assert!(container(&cfg, "w").sleep.never);
    let cfg = Project::new("stamps", &[("doze.hcl", "container \"w\" {\n  count = 2\n  image = \"a:${count.index}\"\n  port = 9000 + count.index\n}\n")])
        .load(false)
        .unwrap();
    assert_eq!(container(&cfg, "w_1").image, "a:1");
    assert_eq!(cfg.instance("w_1").unwrap().port, 9001);
}

#[test]
fn the_shape_pass_reads_a_container_and_counts_it() {
    let cfg = Project::new("shape", &[("doze.hcl", SEARCH)])
        .load(true)
        .unwrap();
    assert_eq!(cfg.instance("search").unwrap().kind(), Kind::Container);
    assert_eq!(cfg.containers.len(), 1);
    // A disabled container is declared but not run.
    let cfg = load_src(
        "off",
        "container \"x\" {\n  image = \"a\"\n  enabled = false\n}\n",
    )
    .unwrap();
    assert!(!cfg.instance("x").unwrap().enabled);
}

#[test]
fn a_misspelt_block_is_pointed_at_container() {
    let e = load_src("typo", "containr \"x\" {\n  image = \"a\"\n}\n").unwrap_err();
    assert!(
        said(&e).contains("did you mean \"container\""),
        "{}",
        said(&e)
    );
}

#[test]
fn host_port_moves_where_doze_fronts_it_and_not_its_own_port() {
    let src = "container \"web\" {\n  image = \"nginx:1.27-alpine\"\n  port = 80\n  host_port = 8088\n}\noutput \"u\" {\n  value = container.web.url\n}\n";
    let cfg = load_src("host-port", src).unwrap();
    assert_eq!(
        cfg.instance("web").unwrap().port,
        8088,
        "doze fronts it here"
    );
    assert_eq!(
        container(&cfg, "web").port,
        80,
        "the image still listens on its own port"
    );
    assert_eq!(cfg.outputs["u"].value, "http://127.0.0.1:8088");
    assert!(
        container(&cfg, "web").host_port,
        "it asked for a 127.0.0.1 port"
    );
    // Without host_port the two are one, and it asked for no 127.0.0.1 port of its own.
    let cfg = load_src(
        "one-port",
        "container \"web\" {\n  image = \"m\"\n  port = 7700\n}\n",
    )
    .unwrap();
    assert_eq!(
        (
            cfg.instance("web").unwrap().port,
            container(&cfg, "web").port
        ),
        (7700, 7700)
    );
    assert!(!container(&cfg, "web").host_port);
    for (src, want) in [
        (
            "container \"web\" {\n  image = \"m\"\n  host_port = 8088\n}\n",
            "give it a port too",
        ),
        (
            "container \"web\" {\n  image = \"m\"\n  port = 80\n  host_port = 0\n}\n",
            "host_port 0 is out of range",
        ),
    ] {
        let e = load_src("host-port-bad", src).unwrap_err();
        assert!(said(&e).contains(want), "{src}: {}", said(&e));
    }
}

#[test]
fn with_names_a_container_reads_the_stacks_doze_names() {
    let src = "stack = \"market\"\ndefaults {\n  names = true\n}\napp \"api\" {\n  run = \"api\"\n  port = 8080\n}\ncontainer \"c\" {\n  image = \"m\"\n  env = { API = app.api.url }\n}\n";
    let cfg = load_src("vm-names", src).unwrap();
    assert_eq!(
        container(&cfg, "c").env["API"],
        "http://api.market.doze:8080"
    );
}

const UNSET: &str = r#"
container "web" {
  image = "nginx:1"
  port  = 80
  env = {
    PASSWORD = env("WEB_PASSWORD")
    MODE     = env("WEB_MODE", "dev")
    BOTH     = env("WEB_A", env("WEB_B"))
    TEST     = env("WEB_MAYBE") != "" ? "yes" : "no"
  }
  mount {
    source = env("SITE_DIR", "./SITE_DIR-is-not-set")
    path   = "/site"
  }
}
"#;

#[test]
fn a_variable_nothing_sets_is_said_and_no_folder_stands_in_for_it() {
    for shape in [false, true] {
        let p = Project::new(&format!("unset-{shape}"), &[("doze.hcl", UNSET)]);
        let cfg = p.load(shape).unwrap();
        let web = container(&cfg, "web");
        assert!(web.mounts.is_empty(), "{:?}", web.mounts);
        assert_eq!(web.unset_mounts[0].variable, "SITE_DIR");
        let said = cfg.start_warnings.join("\n");
        for name in ["WEB_PASSWORD", "WEB_B", "SITE_DIR"] {
            assert!(said.contains(name), "{name} is not in {said}");
        }
        for name in ["WEB_MODE", "WEB_A", "WEB_MAYBE"] {
            assert!(!said.contains(name), "{name} is in {said}");
        }
        assert_eq!(cfg.start_warnings.len(), 3, "{said}");
        // `doze lint` says them too.
        assert!(cfg.start_warnings.iter().all(|w| cfg.warnings.contains(w)));
        assert!(!p.root.join("stack/SITE_DIR-is-not-set").exists());
        // Somebody's own folder of that name is mounted.
        std::fs::create_dir_all(p.root.join("stack/SITE_DIR-is-not-set")).unwrap();
        let cfg = p.load(shape).unwrap();
        assert_eq!(container(&cfg, "web").mounts.len(), 1);
        assert_eq!(cfg.start_warnings.len(), 2);
    }
}

#[test]
fn a_variable_the_projects_dotenv_sets_is_set_and_one_nothing_sets_is_said_once() {
    let files = [
        ("doze.hcl", UNSET),
        (".env", "WEB_PASSWORD=s3cret\nSITE_DIR=./site\n"),
    ];
    let p = Project::new("unset-dotenv", &files);
    std::fs::create_dir_all(p.root.join("stack/site")).unwrap();
    let cfg = p.load(false).unwrap();
    assert_eq!(container(&cfg, "web").mounts.len(), 1);
    assert_eq!(cfg.start_warnings.len(), 1, "{:?}", cfg.start_warnings);
    let said = cfg.warnings.join("\n");
    assert!(
        !said.contains("WEB_PASSWORD") && !said.contains("s3cret"),
        "{said}"
    );
    assert_eq!(said.matches("env(\"WEB_B\") is empty").count(), 1, "{said}");
}

#[test]
fn a_block_that_is_off_or_an_app_says_nothing_of_its_variables() {
    for src in [
        UNSET.replace("image = ", "enabled = false\n  image = "),
        "app \"a\" {\n  run = \"a\"\n  env = { X = env(\"NOTHING_SETS\") }\n}\n".to_owned(),
    ] {
        let cfg = load_src("unset-off", &src).unwrap();
        assert!(cfg.start_warnings.is_empty(), "{:?}", cfg.start_warnings);
    }
}
