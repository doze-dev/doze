//! `doze add` and `doze init` with a whole registry: its modules declare what doze-detect's
//! `tests/fixtures/oracle/kinds.json` says, the database engines among them, plus kvrocks. `init` writes for each of
//! doze-detect's projects what its `expected.json` holds; `add` writes every well-known image as a container, though a
//! module of the same name is there, and what each writes is a file doze reads.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;

use doze_cli::Terminals;
use serde_json::Value;
use std::path::Path;

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The registry: Go's built-in module facts, declared by the modules.
fn registry(sb: &fixture::Sandbox) {
    let kinds: Value = serde_json::from_str(
        &std::fs::read_to_string(
            manifest().join("../doze-detect/tests/fixtures/oracle/kinds.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let mut list: Vec<Value> = kinds.as_array().unwrap().clone();
    list.push(
        serde_json::json!({"module": "kvrocks", "label": "kvrocks", "port": 6380, "version": "2",
        "category": "database", "go": [], "npm": [], "images": [], "env": {}}),
    );
    let reg = sb.registry();
    let mut names = Vec::new();
    for k in &list {
        let m = k["module"].as_str().unwrap();
        names.push(format!("\"{m}\":{{}}"));
        let dir = reg.join("doze").join(m);
        std::fs::create_dir_all(&dir).unwrap();
        // The engine majors Go's catalog gave: the seed version, or none (aws).
        let mut idx = fixture::index_for(m, &[("0.3.0", 2, "")]);
        let engines: Vec<String> = k["version"]
            .as_str()
            .filter(|v| !v.is_empty())
            .map(String::from)
            .into_iter()
            .collect();
        for r in idx.releases.values_mut() {
            r.engines = engines.clone();
        }
        let payload = doze_cli::registry::index::payload(&idx);
        idx.signature = fixture::sign_hex(
            &fixture::test_key(),
            &doze_cli::registry::signed::sha256_hex(payload.as_bytes()),
        );
        std::fs::write(dir.join("index.yaml"), fixture::index_text(&idx)).unwrap();
        let list_of = |key: &str| serde_json::to_string(&k[key]).unwrap();
        let env: Vec<String> = k["env"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(e, a)| format!("        {e}: {}", a.as_str().unwrap()))
            .collect();
        let mut meta = format!(
            "title: {m}\ntagline: {m}\ncategory: {}\nengine: {m}\nport: {}\nexample: x\nexampleLabel: {}\n",
            k["category"].as_str().unwrap(),
            k["port"],
            k["label"].as_str().unwrap()
        );
        if let Some(v) = k["version"].as_str().filter(|v| !v.is_empty()) {
            meta.push_str(&format!("defaultVersion: \"{v}\"\n"));
        }
        meta.push_str(&format!(
            "detect:\n    packages:\n        go: {}\n        npm: {}\n    images: {}\n",
            list_of("go"),
            list_of("npm"),
            list_of("images")
        ));
        if !env.is_empty() {
            meta.push_str(&format!("    env:\n{}\n", env.join("\n")));
        }
        std::fs::write(dir.join("meta.yaml"), meta).unwrap();
    }
    std::fs::write(
        reg.join("index.json"),
        format!(
            "{{\"namespaces\":{{\"doze\":{{\"modules\":{{{}}}}}}}}}",
            names.join(",")
        ),
    )
    .unwrap();
}

/// Runs `doze add` with `args` over `initial` and gives the file.
fn add(name: &str, initial: &str, online: bool, args: &[&str]) -> (fixture::Ran, String) {
    let sb = fixture::Sandbox::new(&format!("add-{name}"));
    registry(&sb);
    let file = sb.project().join("doze.hcl");
    if !initial.is_empty() {
        std::fs::write(&file, initial).unwrap();
    }
    let host = fixture::FakeHost::default();
    let words: Vec<&str> = std::iter::once("add").chain(args.iter().copied()).collect();
    let ran = fixture::run(&sb, &host, Terminals::default(), online, &words);
    if file.exists() {
        let lint = fixture::run(&sb, &host, Terminals::default(), online, &["lint"]);
        assert_eq!(lint.code, 0, "{args:?}: {}{}", lint.stdout, lint.stderr);
    }
    (ran, std::fs::read_to_string(&file).unwrap_or_default())
}

#[test]
fn every_known_image_is_added_as_a_container_without_the_registry() {
    for r in doze_detect::recipes::RECIPES {
        let (ran, text) = add(r.name, "", false, &[r.name]);
        if r.image.is_empty() {
            assert_eq!((ran.code, text.as_str()), (1, ""), "{}", r.name);
            continue;
        }
        assert_eq!(ran.code, 0, "{}: {}", r.name, ran.stderr);
        let block = format!("container \"{}\" {{\n", r.label);
        assert!(text.contains(&block), "{}: {text}", r.name);
        assert!(!text.contains("module "), "{}: {text}", r.name);
    }
}

#[test]
fn a_new_block_keeps_what_is_there() {
    let mine = "# mine\nstack = \"shop\"\n\ndefaults {\n  names = false\n}\n\ncontainer \"db\" {\n  image = \"postgres:16\" # pinned\n  port  = 5432\n}\n\n# the api\napp \"api\" {\n  run  = \"go run .\"\n  port = 8080\n}\n";
    let (ran, text) = add("keeps", mine, true, &["postgres", "--version", "17"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let added = text
        .strip_prefix(mine)
        .expect("what was there is as it was");
    assert_eq!(
        added,
        "\ncontainer \"db2\" {\n  image     = \"postgres:17\"\n  port      = 5432\n  host_port = 5433\n  \
         ready     = exec(\"pg_isready -h 127.0.0.1 -U app\")\n  \
         url       = \"postgres://app:app@$HOST:$PORT/app?sslmode=disable\"\n\n  env = {\n    \
         POSTGRES_USER     = \"app\"\n    POSTGRES_PASSWORD = \"app\"\n    POSTGRES_DB       = \"app\"\n  }\n\n  \
         volume \"data\" {\n    path = \"/var/lib/postgresql/data\"\n  }\n}\n"
    );
    // A file whose last line has no end, and a block on one line.
    let open = "defaults { names = false }\nmodule kafka \"events\" { version = 4 }";
    let (ran, text) = add("no-newline", open, true, &["kafka"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(text.starts_with(open), "{text}");
    assert!(
        text.contains("module kafka \"events2\"") && text.contains("port    = 9093"),
        "the first has the module's usual 9092: {text}"
    );
}

#[test]
fn what_is_not_a_known_image_is_a_module_or_what_as_says() {
    for (args, want) in [
        (
            &["kafka", "bus", "--port", "9093", "--version", "4"][..],
            "module kafka \"bus\" {\n  version = 4\n  port    = 9093\n}",
        ),
        (
            &["localhost:5000/Shop:RC1", "--version", "RC2"],
            "container \"shop\" {\n  image = \"localhost:5000/Shop:RC2\"\n}",
        ),
        (&["postgres:17"], "path = \"/var/lib/postgresql/data\""),
        (&["aws"], "module aws \"cloud\" {\n  port = 4566\n}"),
        (
            &["pgvector/pgvector:pg17", "--as", "container"],
            "image = \"pgvector/pgvector:pg17\"",
        ),
        (
            &["ghcr.io/me/my_app:3", "--as", "container", "--port", "80"],
            "container \"my-app\" {\n  image = \"ghcr.io/me/my_app:3\"\n  port  = 80\n}",
        ),
        (
            &["nginx", "--as", "container"],
            "container \"nginx\" {\n  image = \"nginx\"\n}",
        ),
        (&["nats", "--as", "download"], "service \"nats\" {"),
        (&["my_thing"], "service \"my-thing\" {"),
    ] {
        let (ran, text) = add("other", "", true, args);
        assert_eq!(ran.code, 0, "{args:?}: {}", ran.stderr);
        assert!(text.contains(want), "{args:?}: {text}");
        assert!(!text.contains("docker run"), "{text}");
    }
    for args in [
        &["postgres", "--as", "installed"][..],
        &["kafka", "--as", "container"],
        &["minio", "--as", "container"],
    ] {
        let (ran, text) = add("no-way", "", true, args);
        assert_eq!(
            (ran.code, text.as_str()),
            (1, ""),
            "{args:?}: {}",
            ran.stdout
        );
    }
}

/// A file as its blocks (split at blank lines at the top level), the module blocks sorted: `init` has them in the
/// registry's order.
fn blocks(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![String::new()];
    for line in text.lines() {
        if line.is_empty()
            && out
                .last()
                .is_some_and(|b| !b.contains('{') || b.ends_with("\n}\n"))
        {
            out.push(String::new());
        } else {
            let last = out.last_mut().unwrap();
            last.push_str(line);
            last.push('\n');
        }
    }
    let is_module = |b: &String| b.lines().any(|l| l.starts_with("module "));
    let mut modules: Vec<String> = out.iter().filter(|b| is_module(b)).cloned().collect();
    modules.sort();
    out.retain(|b| !is_module(b));
    out.extend(modules);
    out
}

#[test]
fn init_writes_what_is_expected_of_every_project() {
    let oracle = manifest().join("../doze-detect/tests/fixtures/oracle");
    let want: std::collections::BTreeMap<String, String> =
        serde_json::from_str(&std::fs::read_to_string(oracle.join("expected.json")).unwrap())
            .unwrap();
    let (mut compared, mut differ) = (0, Vec::new());
    for (name, want) in want.iter().filter(|(_, w)| !w.is_empty()) {
        let sb = fixture::Sandbox::new(&format!("init-{name}"));
        registry(&sb);
        let dir = sb.root.join(name);
        copy(&oracle.join("projects").join(name), &dir);
        let host = fixture::FakeHost::default();
        let run =
            |args: &[&str]| fixture::run_in(&sb, &host, Terminals::default(), true, &dir, args);
        let ran = run(&["-y", "init"]);
        let got = std::fs::read_to_string(dir.join("doze.hcl")).unwrap_or_default();
        compared += 1;
        if ran.code != 0 || blocks(&got) != blocks(want) {
            differ.push(format!(
                "{name} (exit {}):\n--- want\n{want}\n--- got\n{got}{}",
                ran.code, ran.stderr
            ));
        }
        // Run again: refused, then the same file with --force.
        assert_eq!(run(&["-y", "init"]).code, 1, "{name}");
        assert_eq!(run(&["-y", "init", "--force"]).code, 0, "{name}");
        let again = std::fs::read_to_string(dir.join("doze.hcl")).unwrap_or_default();
        assert_eq!(again, got, "{name}: init twice");
    }
    assert!(compared > 90, "compared {compared}");
    assert!(
        differ.is_empty(),
        "{} of {compared} differ:\n{}",
        differ.len(),
        differ.join("\n")
    );
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dst = to.join(e.file_name());
        if e.path().is_dir() {
            copy(&e.path(), &dst);
        } else {
            std::fs::copy(e.path(), dst).unwrap();
        }
    }
}
