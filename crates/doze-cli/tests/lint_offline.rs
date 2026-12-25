//! `doze lint` reads doze.hcl and what this machine already holds, and nothing else: it does not write doze.lock, does
//! not write the doze home (no module documentation cached, no registry asked) and does not wait for a registry.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::Command;

#[test]
fn lint_writes_nothing_and_asks_no_registry() {
    writes_nothing("plain", &["lint"]);
}

/// `doze update` asks it of the new doze beside a running stack.
#[test]
fn neither_does_the_question_doze_update_asks() {
    writes_nothing("to-start", &["lint", "--to-start"]);
}

fn writes_nothing(tag: &str, args: &[&str]) {
    let root = std::env::temp_dir().join(format!("dz-lint-offline-{tag}-{}", std::process::id()));
    let (project, home, registry) = (root.join("p"), root.join("h"), root.join("r"));
    for d in [&project, &home, &registry] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(
        project.join("doze.hcl"),
        "module viewdb \"cache\" {\n  version = 9\n  maxmemory_polcy = \"lru\"\n}\n",
    )
    .unwrap();
    let lock = "doze: 0.2.1\nmodules:\n    doze/viewdb:\n        version: 0.2.1\n";
    std::fs::write(project.join("doze.lock"), lock).unwrap();
    // A registry folder lint would copy files from into the home if it asked: it must stay empty and so must the home.
    let out = Command::new(env!("CARGO_BIN_EXE_doze"))
        .args(args)
        .current_dir(&project)
        .env("DOZE_HOME", &home)
        .env(doze_fetch::registry::OVERRIDE_VAR, &registry)
        .env_remove("DOZE_ZONE")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        said.contains("not checked (no documentation on this machine): viewdb"),
        "{said}"
    );
    assert!(said.contains("doze modules docs viewdb keeps it"), "{said}");
    assert_eq!(
        std::fs::read_to_string(project.join("doze.lock")).unwrap(),
        lock
    );
    assert_eq!(
        std::fs::read_dir(&home).unwrap().count(),
        0,
        "lint wrote into the doze home"
    );
    let _ = std::fs::remove_dir_all(&root);
}
