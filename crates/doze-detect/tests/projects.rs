//! Whole projects, from their files to the doze.hcl `doze init` writes for them.
//!
//! - `tests/fixtures/stacks` holds one folder for each well-known image, from a Compose file and from code, and for
//!   what a Compose file may say; `doze.hcl.expected` beside the project is what is written.
//! - `tests/fixtures/oracle/projects` holds 120 generated projects (go.mod, main packages, package.json, Compose files,
//!   Makefiles, env files) and a copy of a real one (`shop`); `expected.json` is what is written for each.
//!
//! `DOZE_BLESS=1 cargo test -p doze-detect --test projects` rewrites the expected files. Every one of them is read by
//! the real parser, so a recipe cannot say what doze does not accept.
//!
//! The registry's modules declare here what `kinds.json` says, the database engines among them, so these also hold
//! that a container is chosen where a module could be.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use doze_config::modules::{ModuleInfo, Modules};
use doze_config::{Config, Host, Options};
use doze_detect::{Container, Declared, recipes, scaffold, scan};
use doze_module_proto::msg::hints::Detect;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Five modules and what they declare (tests/fixtures/oracle/kinds.json).
pub fn kinds() -> Vec<Declared> {
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(fixtures().join("kinds.json")).unwrap())
            .unwrap();
    let list = |k: &serde_json::Value| -> Vec<String> {
        k.as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_owned())
            .collect()
    };
    v.as_array()
        .unwrap()
        .iter()
        .map(|k| Declared {
            module: k["module"].as_str().unwrap().into(),
            label: k["label"].as_str().unwrap().into(),
            port: u16::try_from(k["port"].as_u64().unwrap()).unwrap(),
            version: k["version"].as_str().unwrap().into(),
            category: k["category"].as_str().unwrap().into(),
            detect: Detect {
                packages: BTreeMap::from([
                    ("go".into(), list(&k["go"])),
                    ("npm".into(), list(&k["npm"])),
                ]),
                images: list(&k["images"]),
                env: k["env"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(e, a)| (e.clone(), a.as_str().unwrap().to_owned()))
                    .collect(),
            },
            about: String::new(),
            client_env: Vec::new(),
        })
        .collect()
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/oracle")
}

/// A machine whose variables are given by name.
struct Machine(fn(&str) -> Option<String>);

/// Every variable has a value that would break a URL or a template it was put into as it is.
const ALL_SET: Machine =
    Machine(|name| (!name.starts_with("DOZE_")).then(|| "p@$PORT/${x}".into()));
/// Nothing is set but what every machine has: the first run of a project.
const NONE_SET: Machine = Machine(|name| (name == "HOME").then(|| "/home/me".into()));

impl Host for Machine {
    fn env_lookup(&self) -> doze_hcl::funcs::EnvLookup {
        Arc::new(self.0)
    }
    fn cwd(&self) -> PathBuf {
        PathBuf::from("/work")
    }
    fn home_dir(&self) -> Option<PathBuf> {
        Some(PathBuf::from("/home/me"))
    }
    fn valid_domain(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn route_domain(&self, host: &str) -> String {
        host.to_owned()
    }
    fn unnamed(&self, _: &Path, _: Option<&str>) -> Option<doze_config::model::Unnamed> {
        None
    }
    fn check_certificate(&self, _: &Path, _: &Path, _: &str) -> Result<(), String> {
        Ok(())
    }
}

/// The modules of `kinds.json`, as far as a config asks.
struct Known;

impl Modules for Known {
    fn lookup(&self, ty: &str, _: &str) -> Option<ModuleInfo> {
        self.cached(ty)
    }
    fn cached(&self, ty: &str) -> Option<ModuleInfo> {
        kinds()
            .iter()
            .any(|k| k.module == ty)
            .then(ModuleInfo::default)
    }
    fn names(&self) -> Vec<String> {
        kinds().into_iter().map(|k| k.module).collect()
    }
}

/// The text as doze reads it, its ports checked against one another, on a machine with every variable set and on one
/// with none.
fn load(text: &str) -> Result<Config, String> {
    load_on(&NONE_SET, text).map_err(|e| format!("with no variables set: {e}"))?;
    load_on(&ALL_SET, text)
}

fn load_on(machine: &Machine, text: &str) -> Result<Config, String> {
    let opts = Options {
        host: machine,
        modules: &Known,
        vars: BTreeMap::new(),
        version: "dev".into(),
        shares: &doze_config::NoShares,
    };
    let modules = text.lines().any(|l| l.starts_with("module "));
    let cfg = doze_config::parse(text, "/work/doze.hcl", &opts, modules);
    let cfg = cfg.map_err(|e| e.to_string())?;
    doze_config::clash::ports(&cfg, &Known).map_err(|e| e.to_string())?;
    Ok(cfg)
}

/// `got` against the file `want`, or `want` rewritten from it.
fn golden(want: &Path, got: &str, differ: &mut Vec<String>) {
    if std::env::var_os("DOZE_BLESS").is_some() {
        std::fs::write(want, got).unwrap();
    }
    let have = std::fs::read_to_string(want)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    if have != got {
        differ.push(format!(
            "{}:\n--- want\n{have}\n--- got\n{got}",
            want.display()
        ));
    }
}

fn none(differ: &[String]) {
    assert!(
        differ.is_empty(),
        "{} differ:\n{}",
        differ.len(),
        differ.join("\n")
    );
}

#[test]
fn every_stack_is_written_as_expected_and_loads() {
    let stacks = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stacks");
    let mut differ = Vec::new();
    let mut seen = 0;
    for dir in std::fs::read_dir(stacks).unwrap() {
        let dir = dir.unwrap().path();
        let text = scaffold(&scan(&dir, &kinds()));
        seen += 1;
        golden(&dir.join("doze.hcl.expected"), &text, &mut differ);
        if let Err(e) = load(&text) {
            differ.push(format!("{} does not load: {e}\n{text}", dir.display()));
        }
        assert!(
            !text.contains("never-in-doze-hcl"),
            "a secret of .env was copied:\n{text}"
        );
        assert!(!text.contains("docker run"), "{text}");
        // A remark is also printed: what a health check signs in with stays out of it.
        let said = text.lines().filter(|l| l.trim_start().starts_with('#'));
        for line in said {
            assert!(!line.contains("not-in-a-remark"), "{line}");
        }
    }
    assert!(seen > 15, "the stacks are there");
    none(&differ);
}

#[test]
fn every_project_is_written_as_expected_and_loads() {
    let file = fixtures().join("expected.json");
    let want: BTreeMap<String, String> =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert!(want.len() > 100, "the corpus is there");
    let kinds = kinds();
    let mut differ = Vec::new();
    let mut got = BTreeMap::new();
    for name in want.keys() {
        let found = scan(&fixtures().join("projects").join(name), &kinds);
        let text = if found.is_empty() {
            String::new()
        } else {
            scaffold(&found)
        };
        if let Err(e) = load(&text) {
            differ.push(format!("{name} does not load: {e}\n{text}"));
        }
        got.insert(name.clone(), text);
    }
    let text = serde_json::to_string_pretty(&got).unwrap() + "\n";
    golden(&file, &text, &mut differ);
    none(&differ);
}

/// Each recipe's new block is one doze reads, with a url that signs in as the block's own variables say.
#[test]
fn every_recipe_is_a_block_doze_reads() {
    let mut urls = BTreeMap::new();
    for r in recipes::RECIPES.iter().filter(|r| !r.image.is_empty()) {
        let text = Container::fresh(r, r.label, r.image).render(true);
        let cfg = load(&text).unwrap_or_else(|e| panic!("{}: {e}\n{text}", r.name));
        let [c] = cfg.containers.as_slice() else {
            panic!("one block:\n{text}")
        };
        let env = |names: &[&str]| {
            let one = names
                .iter()
                .find_map(|n| r.env.iter().find(|(k, _)| k == n));
            one.map(|(_, v)| (*v).to_owned())
        };
        let login = r.login.unwrap_or_default();
        let (user, password) = (env(login.user), env(login.password));
        let signed = match (&user, &password) {
            (Some(u), Some(p)) => format!("{u}:{p}@"),
            (None, None) if !login.admin.is_empty() => format!("{}@", login.admin),
            (None, None) => String::new(),
            other => panic!("{}: half a login: {other:?}", r.name),
        };
        let database = env(login.database).map_or(String::new(), |d| format!("/{d}"));
        let want = if r.scheme.is_empty() {
            String::new()
        } else {
            format!("{}://{signed}$HOST:$PORT{database}", r.scheme)
        };
        let (base, query) = c.url.split_once('?').unwrap_or((&c.url, ""));
        assert_eq!(base.trim_end_matches('/'), want, "{}", r.name);
        urls.insert(r.name, (user.is_some(), query.to_owned()));
    }
    // An administrator made by variables is in Mongo's own database, not in the one the url names.
    let mongo = urls.get("mongo").unwrap();
    assert_eq!(mongo.1.contains("authSource=admin"), mongo.0);
    assert_eq!(urls.get("postgres").unwrap().1, "sslmode=disable");
}

/// Whatever a Compose file says, the blocks are ones doze reads.
#[test]
fn an_odd_compose_file_still_loads() {
    let odd = [
        "{\"a b\": {image: x}, \"\": {image: x}, \"-\": {image: x}, é: {image: x}, a-b: {image: x}, A_B: {image: x}}",
        "{a: {image: 'x y'}, b: {image: [x]}, c: {image: \"x\\ny\"}, d: x, e: [x], f: }",
        "{a: {image: x, environment: {\"A B\": 1, 'a\"b': '${', for: x, N: \"l1\\nl2 %{if}\", E: '', T: true}}}",
        "{a: {image: x, environment: [A=1, A=2, '=x', B, '']}}",
        "{a: {image: x, command: '', entrypoint: [], user: '', working_dir: rel, init: false, platform: ''}}",
        "{a: {image: x, command: \"echo 'open\"}, b: {image: x, command: \"${CMD} --a ${B:-c d}\"}}",
        "{a: {image: x, volumes: ['d:/d', 'd:/e', 'x:/d/', '/d', 'rel', 'a:b:c:d', '//:/x', './é b:/é b', 3, {type: npipe}]}}",
        "{a: {image: x, ports: [0, 99999, '1:2:3:4', '', {target: x}, '5:5', '5:5/udp', '65535:1'], healthcheck: {}}}",
        "{a: {image: x, healthcheck: {test: ''}}, b: {image: x, healthcheck: {test: [CMD]}, ports: [1]}}",
        "{a: {image: x, depends_on: [a, b, c, b]}, b: {image: x, depends_on: [a]}}",
        "{a: {image: x, profiles: [p]}, b: {image: x, depends_on: [a], environment: {A_HOST: a, U: 'http://a:1/'}}}",
        "{a: {image: x, env_file: [{path: a.env}, b.env], secrets: [s], configs: [{source: c}]}}",
        "{a: {image: postgres, environment: {POSTGRES_USER: 'a b@c', POSTGRES_PASSWORD: 'p$$x\"%'}, tmpfs: [/var/lib/postgresql]}}",
        "{a: {image: 'postgres:18', volumes: ['a:/var/lib/postgresql/data', 'b:/var/lib/postgresql']}}",
        "{a: {image: redis, command: 'redis-server --requirepass'}, b: {image: redis, command: --requirepass \"a b$$\"}}",
        "{a: {image: x, volumes: ['${A}:/a', '${PWD}:/b', '${HOME}:/c', '${A:-}:/d', '${A:+b}:/e', '${A}${B}:/f', '${A:-${B}}:/g']}}",
        "{a: {image: x, healthcheck: {test: '${A}'}}, b: {image: x, ports: [1], healthcheck: {test: [CMD, '${A}']}}}",
        "{a: {image: x, user: '${A}', env_file: '${B}', command: '${C}', environment: {X: '${D:+on}'}}}",
        "{a: {image: 'postgres@sha256:00', command: 'postgres -p 99999 -p'}, b: {image: rabbitmq, environment: {RABBITMQ_NODE_PORT: a}}}",
        "{a: {image: mysql, environment: {MYSQL_USER: $U}, ports: ['53:3306/udp']}, b: {image: ferretdb/ferretdb}}",
    ];
    for services in odd {
        let text = format!("services: {services}\n");
        let found = doze_detect::compose_blocks(&text, "").expect("it is YAML");
        let blocks: Vec<String> = found.iter().map(|c| c.render(true)).collect();
        let blocks = blocks.join("\n");
        load(&blocks).unwrap_or_else(|e| panic!("{e}\n{text}\n{blocks}"));
    }
}

/// A Compose file that is too large is named, as one that is not YAML is (the stack compose-not-yaml).
#[test]
fn a_file_that_is_too_large_is_named() {
    let d = std::env::temp_dir().join(format!("doze-detect-large-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let text = format!("services: {{a: {{image: x}}}} # {}\n", "x".repeat(1 << 20));
    std::fs::write(d.join("compose.yaml"), text).unwrap();
    let r = scan(&d, &[]);
    let _ = std::fs::remove_dir_all(&d);
    assert!(r.containers.is_empty());
    assert!(
        r.left_out[0].contains("compose.yaml was not used"),
        "{:?}",
        r.left_out
    );
}

/// A service that the file builds is an app to finish, as comments that are a block doze reads once the `#` is taken away,
/// with everything the file sets for it; and it is said.
#[test]
fn a_service_that_is_built_is_a_commented_app_with_what_the_file_sets() {
    let text = r#"
services:
  worker:
    build: {context: ./worker, dockerfile: Dockerfile.dev}
    command: ["bundle", "exec", "sidekiq -q mail"]
    ports: ["3000:8080"]
    environment:
      PORT: "8080"
      DATABASE_URL: postgres://app:app@db:5432/app
      LOG_LEVEL: debug
    env_file: .env.worker
    depends_on: [db]
    volumes: ["./worker:/app"]
    healthcheck: {test: "curl -f http://localhost:8080/up"}
  web:
    build: .
  db:
    image: postgres:18
    environment: {POSTGRES_USER: app, POSTGRES_PASSWORD: app}
"#;
    let d = std::env::temp_dir().join(format!("doze-detect-built-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("compose.yaml"), text).unwrap();
    let r = scan(&d, &[]);
    let _ = std::fs::remove_dir_all(&d);
    let hcl = doze_detect::scaffold(&r);
    for want in [
        "# app \"worker\" {",
        "#   dir      = \"worker\"",
        "#   port     = 3000",
        "#   env_file = \".env.worker\"",
        "#   after    = [container.db]",
        "${container.db.address}/app\"",
        "LOG_LEVEL",
        "bundle exec 'sidekiq -q mail'",
        "# # not carried over from compose.yaml: volumes",
        "# app \"web\" {",
        "what Dockerfile runs, without the image",
    ] {
        assert!(hcl.contains(want), "{want}\n{hcl}");
    }
    assert!(!hcl.contains("PORT "), "doze gives an app its port:\n{hcl}");
    assert_eq!(r.drafts.len(), 2);
    for (draft, name) in r.drafts.iter().zip(["worker", "web"]) {
        assert!(draft.said.contains(&format!("builds {name} ")), "{draft:?}");
    }
    // As it stands, and with the drafts taken up.
    load(&hcl).unwrap_or_else(|e| panic!("{e}\n{hcl}"));
    let taken_up: String = r
        .containers
        .iter()
        .map(|c| c.render(false) + "\n")
        .collect();
    let taken_up = r.drafts.iter().fold(taken_up, |all, d| {
        all + &d.block.replace("run = \"\"", "run = \"x\"") + "\n"
    });
    load(&taken_up).unwrap_or_else(|e| panic!("{e}\n{taken_up}"));
}

/// The program found in the project keeps its own block, and what the file sets for it stands above.
#[test]
fn what_the_file_sets_for_an_app_that_was_found_is_not_dropped() {
    let d = std::env::temp_dir().join(format!("doze-detect-found-{}", std::process::id()));
    std::fs::create_dir_all(d.join("cmd/api")).unwrap();
    std::fs::write(d.join("go.mod"), "module shop\n").unwrap();
    std::fs::write(d.join("cmd/api/main.go"), "package main\n").unwrap();
    let text = "services:\n  api: {build: ./api, environment: {STRIPE_KEY: sk_test}}\n";
    std::fs::write(d.join("compose.yaml"), text).unwrap();
    let r = scan(&d, &[]);
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(r.apps.len(), 1, "{r:?}");
    let hcl = doze_detect::scaffold(&r);
    assert!(hcl.contains("#     STRIPE_KEY = \"sk_test\""), "{hcl}");
    assert!(r.drafts[0].said.contains("in a comment above it"), "{r:?}");
}

/// What a file says is one line wherever it is shown.
#[test]
fn no_control_character_is_said() {
    let d = std::env::temp_dir().join(format!("doze-detect-control-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let text = "services:\n  a: {image: x, \"k\\e[2J\": 1}\n  \"b\\e[31m\": {build: .}\n";
    std::fs::write(d.join("compose.yaml"), text).unwrap();
    let r = scan(&d, &[]);
    let _ = std::fs::remove_dir_all(&d);
    let remarks = r.containers.iter().flat_map(|c| &c.remarks);
    let drafts = r.drafts.iter().map(|d| &d.said);
    let said: Vec<&String> = remarks.chain(&r.left_out).chain(drafts).collect();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        !said.iter().any(|s| s.contains(char::is_control)),
        "{said:?}"
    );
}

/// A real project: three apps, api wired to its database, cache and events.
#[test]
fn the_shop_is_recognised() {
    let r = scan(&fixtures().join("projects/shop"), &kinds());
    assert_eq!(r.apps.len(), 3);
    let api = r.apps.iter().find(|a| a.name == "api").unwrap();
    assert_eq!(api.run, "go run ./cmd/api");
    let uses: BTreeMap<&str, &str> = api
        .uses
        .iter()
        .map(|u| (u.env.as_str(), u.kind.as_str()))
        .collect();
    assert_eq!(
        uses,
        BTreeMap::from([
            ("CACHE_ADDR", "redis"),
            ("DATABASE_URL", "postgres"),
            ("KAFKA_BROKERS", "kafka")
        ])
    );
    let modules: Vec<&str> = r.modules.iter().map(|m| m.module.as_str()).collect();
    assert_eq!(modules, ["kafka", "aws"]);
    let containers: Vec<&str> = r.containers.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(containers, ["db", "cache"]);
}

/// A module that declares nothing is never guessed; a well-known image needs no module.
#[test]
fn nothing_declared_no_module_guessed() {
    let r = scan(&fixtures().join("projects/shop"), &[]);
    assert_eq!(
        (r.apps.len(), r.modules.len(), r.containers.len()),
        (3, 0, 2)
    );
}

/// A go.mod with a one-line require and no main package.
#[test]
fn a_one_line_require_is_read() {
    let d = std::env::temp_dir().join(format!("doze-detect-f6-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("go.mod"),
        "module x\n\ngo 1.22\n\nrequire github.com/redis/go-redis/v9 v9.5.1\n",
    )
    .unwrap();
    let r = scan(&d, &kinds());
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(r.containers.len(), 1);
    assert_eq!(
        r.containers.first().unwrap().why,
        "go.mod requires github.com/redis/go-redis/v9"
    );
}

#[test]
fn an_empty_folder_suggests_nothing() {
    let d = std::env::temp_dir().join(format!("doze-detect-empty-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let r = scan(&d, &kinds());
    let _ = std::fs::remove_dir_all(&d);
    assert!(r.is_empty());
}

/// A Makefile with a byte that is not UTF-8 (a Latin-1 comment) is still read, as Go reads bytes (audit finding 6).
#[test]
fn a_latin1_makefile_is_read() {
    let d = std::env::temp_dir().join(format!("doze-detect-latin1-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("Makefile"), b"# caf\xe9\nmigrate:\n\tgoose up\n").unwrap();
    let r = scan(&d, &kinds());
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(r.tasks.len(), 1);
}

/// `..` in the folder is resolved before the stack is named after it (audit finding 2).
#[test]
fn the_stack_is_named_after_the_real_folder() {
    let d = std::env::temp_dir().join(format!("doze-detect-dotdot-{}", std::process::id()));
    std::fs::create_dir_all(d.join("myproj/sub")).unwrap();
    std::fs::write(d.join("myproj/main.go"), "package main\n\nfunc main() {}\n").unwrap();
    std::fs::write(d.join("myproj/go.mod"), "module x\n").unwrap();
    let r = scan(&d.join("myproj/sub/.."), &kinds());
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(r.stack, "myproj");
    assert_eq!(r.apps.first().unwrap().name, "myproj");
}

/// `env()` finds what `.env` says of a variable, as Compose does; what needs a word is one nobody sets, and one whose
/// value there is made of others, which only Compose fills in.
#[test]
fn a_variable_env_finds_in_dotenv_needs_no_word() {
    let compose = "services:\n  a:\n    image: a:1\n    environment: { A: \"${SET}\", B: \"${SET_TOO:-d}\", C: \"${MADE:-d}\", D: \"${NOBODY}\", E: \"${DEFAULT:-d}\" }\n";
    let env = "SET=1\nSET_TOO=2\nMADE=${SET}-x\n";
    let blocks = doze_detect::compose_blocks(compose, env).unwrap();
    let said = blocks[0].render(true);
    let words: Vec<&str> = said.lines().filter(|l| l.contains(".env")).collect();
    assert_eq!(
        words,
        [
            "# set in .env, or where doze runs: NOBODY",
            "# write the whole value in .env, as doze does not fill in a variable there: MADE"
        ],
        "{said}"
    );
}

/// The registry may list a module doze.hcl refuses, and this machine may keep a copy of it: it is never offered or
/// guessed, whatever it is called and says it is recognised by.
#[test]
fn a_module_doze_hcl_refuses_is_never_offered() {
    let mut declared: Vec<Declared> = doze_config::kinds::CONTAINER_INSTEAD
        .iter()
        .map(|(module, _)| Declared {
            module: (*module).into(),
            detect: Detect {
                images: vec!["example.com/its-own".into()],
                ..Detect::default()
            },
            ..Declared::default()
        })
        .collect();
    declared.push(Declared {
        module: "kafka".into(),
        ..Declared::default()
    });
    let left: Vec<&str> = doze_detect::beside_recipes(&declared)
        .iter()
        .map(|d| d.module.as_str())
        .collect();
    assert_eq!(left, ["kafka"]);
}

/// Of the variables a module knows, the one suggested is the one its own client reads, not the first by name: an SDK
/// ignores `AWS_ENDPOINT`, and an app given only that would call the real AWS.
#[test]
fn the_variable_suggested_is_one_the_modules_own_client_reads() {
    let env = ["AWS_ENDPOINT", "AWS_ENDPOINT_URL"].map(|k| (k.to_owned(), "url".to_owned()));
    let mut d = Declared {
        detect: Detect {
            env: env.into_iter().collect(),
            ..Default::default()
        },
        ..Declared::default()
    };
    let suggested = |d: &Declared| doze_detect::wiring(d).map(|(k, _)| k);
    assert_eq!(suggested(&d).as_deref(), Some("AWS_ENDPOINT"));
    d.client_env = vec!["AWS_ACCESS_KEY_ID".into(), "AWS_ENDPOINT_URL".into()];
    assert_eq!(suggested(&d).as_deref(), Some("AWS_ENDPOINT_URL"));
}

const READS: &str = "app.listen(process.env.PORT || 4000)";

/// `.env`, the `dev` script, the code, and what is written of the port.
#[rustfmt::skip]
const PORTS: [(&str, &str, &str, &str); 11] = [
    ("PORT=4100\n", "node a.js", READS, "port = 4100 # PORT in .env"),
    ("A=1\n", "node a.js", READS, "port = 4000 # where the code listens without $PORT"),
    ("PORT=no\n", "node a.js", READS, "port = 4000 "),
    ("A=1\n", "node a.js", "app.listen(process.env.PORT)", "port = 8080"),
    ("A=1\n", "next dev", "", "port = 3000 # where it is without doze"),
    ("PORT=4100\n", "node a.js", "app.listen(3000)", "# No port: it listens on 3000, whatever $PORT says."),
    // Not read: doze would listen at 4100, and send everybody to a program that is at 5173.
    ("PORT=4100\n", "vite", "", "# No port: nothing here reads $PORT."),
    // The script says it, over the code, the framework and .env.
    ("PORT=4100\n", "next dev -p 4000", "", "# port = 4000"),
    ("PORT=4100\n", "vite --port=4000 --host", READS, "# No port: it listens on 4000, whatever $PORT says."),
    ("PORT=4100\n", "next dev -p $PORT", "", "port = 4100 # PORT in .env"),
    ("A=1\n", "node a.js", "", "# No port: nothing here reads $PORT."),
];

/// Where an app is: `PORT` in `.env` wins, then what its code falls back to. One that listens where it likes gets no port, as
/// doze would listen in its place, and why is written there.
#[test]
fn an_app_is_put_where_the_project_has_it() {
    let d = std::env::temp_dir().join(format!("doze-detect-port-{}", std::process::id()));
    let package =
        |script: &str| format!("{{\"name\": \"web\", \"scripts\": {{\"dev\": \"{script}\"}}}}");
    for (env, script, code, want) in PORTS {
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(".env"), env).unwrap();
        std::fs::write(d.join("package.json"), package(script)).unwrap();
        std::fs::write(d.join("a.js"), code).unwrap();
        let hcl = scaffold(&scan(&d, &kinds()));
        let _ = std::fs::remove_dir_all(&d);
        let written = hcl.lines().any(|l| l.trim_start().starts_with("port"));
        assert_eq!(written, !want.starts_with('#'), "{hcl}");
        let one_space = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(one_space(&hcl).contains(&one_space(want)), "{want}\n{hcl}");
        load(&hcl).unwrap();
    }
}
