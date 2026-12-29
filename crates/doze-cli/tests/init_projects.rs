//! `doze init` with a whole registry: its modules declare what doze-detect's `tests/fixtures/oracle/kinds.json` says, the
//! database engines among them, plus kvrocks. It writes for each of doze-detect's projects what its `expected.json`
//! holds, and its wizard writes every well-known image as a container, though a module of the same name is there.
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

#[test]
fn the_wizard_writes_every_known_image_as_a_container_that_doze_reads() {
    let known = doze_detect::recipes::RECIPES.iter();
    for r in known.filter(|r| !r.image.is_empty()) {
        let sb = fixture::Sandbox::new(&format!("wizard-{}", r.name));
        registry(&sb);
        let host = fixture::FakeHost::default();
        host.answers
            .borrow_mut()
            .extend([r.name, "", ""].map(String::from));
        let tty = Terminals {
            stdin: true,
            stdout: true,
            stderr: true,
        };
        let ran = fixture::run(&sb, &host, tty, false, &["init", "--wizard"]);
        // 11: with no registry the modules are not known, and it says so.
        assert_eq!(ran.code, 11, "{}: {}", r.name, ran.stderr);
        let text = std::fs::read_to_string(sb.project().join("doze.hcl")).unwrap();
        let block = format!("container \"{}\" {{\n", r.label);
        assert!(text.contains(&block), "{}: {text}", r.name);
        assert!(!text.contains("module "), "{}: {text}", r.name);
        let lint = fixture::run(&sb, &host, Terminals::default(), false, &["lint"]);
        assert_eq!(lint.code, 0, "{}: {}{}", r.name, lint.stdout, lint.stderr);
    }
}

/// A name that is misspelt is asked again, not left out of the file; and the file has the stack's name, so that a renamed
/// folder is still the same stack.
#[test]
fn a_misspelt_name_is_asked_again() {
    let sb = fixture::Sandbox::new("misspelt");
    let host = fixture::FakeHost::default();
    host.answers
        .borrow_mut()
        .extend(["postgrs valkey", "postgres valkey", "", ""].map(String::from));
    let tty = Terminals {
        stdin: true,
        stdout: true,
        stderr: true,
    };
    let ran = fixture::run(&sb, &host, tty, false, &["init", "--wizard"]);
    assert_eq!(ran.code, 11, "{}", ran.stderr);
    let said = "There is no \"postgrs\" in the list; did you mean postgres?\n";
    assert_eq!(ran.stdout.matches(said).count(), 1, "{}", ran.stdout);
    let text = std::fs::read_to_string(sb.project().join("doze.hcl")).unwrap();
    for want in [
        "stack = \"project\"\n",
        "container \"db\" {",
        "container \"cache\" {",
    ] {
        assert!(text.contains(want), "{want}\n{text}");
    }
}

/// The block in the starter file is the whole of one: with the # before its lines gone, doze reads it.
#[test]
fn the_block_in_the_starter_file_is_one_that_doze_reads() {
    let sb = fixture::Sandbox::new("starter");
    registry(&sb);
    let host = fixture::FakeHost::default();
    let run = |args: &[&str]| fixture::run(&sb, &host, Terminals::default(), true, args);
    assert_eq!(run(&["init"]).code, 0);
    let file = sb.project().join("doze.hcl");
    let text = std::fs::read_to_string(&file).unwrap();
    let (before, rest) = text.split_once("# container \"db\" {").unwrap();
    let (block, _) = rest.split_once("\n# }\n").unwrap();
    let block = block.replace("\n# ", "\n").replace("\n#\n", "\n\n");
    let taken = format!("{before}container \"db\" {{{block}\n}}\n");
    std::fs::write(&file, &taken).unwrap();
    let lint = run(&["--json", "lint"]);
    assert_eq!(lint.code, 0, "{taken}{}{}", lint.stdout, lint.stderr);
    assert!(
        doze_hcl::fmt::format(taken.as_bytes()) == taken.as_bytes(),
        "{taken}"
    );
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
