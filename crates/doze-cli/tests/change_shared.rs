//! Two projects ask for one shared container with other settings: `doze up` of the second changes nothing that the first
//! has before somebody said so, and `--change-shared` says it. Real daemons in a doze home of their own; no containers
//! engine is there, and no container is woken.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;

#[allow(dead_code)]
#[path = "support/two.rs"]
mod two;

use std::path::PathBuf;
use two::{Said, Two};

#[test]
fn up_changes_what_another_project_uses_only_when_told_to() {
    if !setup::sockets() {
        return;
    }
    let two = Two::new();
    two.ok("market", &["up", "web"]);
    // Nobody said it: refused, and nothing started.
    for args in [
        &["up", "web"][..],
        &["up", "web", "-y"],
        &["up", "web", "--dry-run"],
        &["lint", "--to-start"],
        &["sync", "--dry-run"],
        &["sync", "-y"],
    ] {
        two.refused("shop", "market", args);
        assert!(!two.runs("shop"), "{args:?} started the stack");
    }
    // What a program reads of it.
    for args in [
        &["--json", "-y", "up", "web"][..],
        &["--json", "lint", "--to-start"],
    ] {
        let said = two.refused("shop", "market", args);
        let v: serde_json::Value = serde_json::from_str(said.trim()).unwrap();
        let differs = &v["error"]["differs"];
        assert_eq!(differs.as_array().map(Vec::len), Some(1), "{said}");
        assert_eq!(differs[0]["instance"], "db");
        assert_eq!(differs[0]["name"], "postgres-18");
        assert_eq!(differs[0]["projects"][0]["name"], "market");
        assert_eq!(differs[0]["settings"][0], "POSTGRES_PASSWORD");
    }
    // As if it was said, with nothing changed.
    two.ok("shop", &["lint", "--to-start", "--change-shared"]);
    let plan = two.ok("shop", &["up", "web", "--dry-run", "--change-shared"]);
    assert!(
        plan.contains("change the shared container postgres-18")
            && plan.contains("POSTGRES_PASSWORD, for market too"),
        "{plan}"
    );
    two.refused("shop", "market", &["lint", "--to-start"]);
    // Said: it has shop's settings now, and it is market's that differ.
    two.ok("shop", &["up", "web", "--change-shared"]);
    assert!(two.runs("shop"));
    two.ok("shop", &["lint", "--to-start"]);
    two.refused("market", "shop", &["lint", "--to-start"]);
    // The running stack is changed the same way.
    two.write("shop", "third-secret");
    two.refused("shop", "market", &["up", "web"]);
    two.ok("shop", &["up", "web", "--change-shared"]);
    two.ok("shop", &["up", "web"]);
}

/// Another project may come up with other settings between this one's look and its start: what was not to be seen then is
/// said once the daemon runs, before anything is awake.
#[test]
fn up_is_told_of_it_by_a_project_that_came_up_meanwhile() {
    if !setup::sockets() {
        return;
    }
    let two = Two::new();
    let q = |p: PathBuf| format!("'{}'", p.display());
    let market = two.config("market");
    // The program that `up` starts as shop's daemon: market is up before it is.
    let exe = two.0.root.join("doze.sh");
    let script = format!(
        "#!/bin/sh\nexport DOZE_HOME={home} DOZE_CONTAINERS_RUN={run} DOZE_ZONE=off\ncase \"$*\" in\n*/shop/doze.hcl*) (cd {folder} && {doze} up web) >/dev/null 2>&1 </dev/null || exit 9 ;;\nesac\nexec {doze} \"$@\"\n",
        home = q(two.0.home()),
        run = q(two.0.root.join("run")),
        folder = q(market.parent().unwrap().to_owned()),
        doze = q(PathBuf::from(env!("CARGO_BIN_EXE_doze"))),
    );
    std::fs::write(&exe, script).unwrap();
    let runs = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&exe, runs).unwrap();
    let (_other, mut host, _) = setup::prepare(&[]);
    host.env
        .insert("DOZE_HOME".into(), two.0.home().display().to_string());
    host.daemon_exe = Some(exe);
    let config = two.config("shop").display().to_string();
    let args = ["up", "web", "--config", config.as_str()];
    let r = fixture::run(&two.0, &host, doze_cli::Terminals::default(), false, &args);
    assert_ne!(r.code, 0, "{}{}", r.stdout, r.stderr);
    assert!(two.runs("market") && two.runs("shop"), "{}", r.stderr);
    for words in [
        "market uses the shared container",
        "POSTGRES_PASSWORD",
        "woke nothing of it",
        "doze up --change-shared",
    ] {
        assert!(r.stderr.contains(words), "{words:?} in {}", r.stderr);
    }
    assert!(!r.stderr.contains("-secret"), "{}", r.stderr);
}

/// The daemon of the shared containers may not run when the second project comes up: its record says it all the same, and
/// no daemon is started for the question.
#[test]
fn up_is_told_of_it_while_no_daemon_runs() {
    if !setup::sockets() {
        return;
    }
    let two = Two::new();
    two.ok("market", &["up", "web"]);
    two.ok("market", &["down"]);
    let owner = doze_projects::shared::key(&two.0.home());
    let gone = || doze_projects::daemon_pid(&owner).is_none_or(|p| !p.alive);
    if let Some(p) = doze_projects::daemon_pid(&owner).filter(|p| p.alive) {
        doze_os::process::terminate(p.pid).unwrap();
    }
    let since = std::time::Instant::now();
    while !gone() && since.elapsed() < std::time::Duration::from_secs(20) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let said = two.refused("shop", "market", &["up", "web"]);
    assert!(said.contains("nothing was stopped or started"), "{said}");
    assert!(gone() && !two.runs("shop"));
    two.ok("shop", &["up", "web", "--change-shared"]);
}

/// At a terminal it is asked: a no changes nothing, a yes changes it for both.
#[test]
fn a_person_at_a_terminal_is_asked() {
    if !setup::sockets() {
        return;
    }
    let two = Two::new();
    two.ok("market", &["up", "web"]);
    let question = "market uses it too: change it for both? [y/N]";
    let Said(code, drawn) = two.typed("shop", &["up", "web"], "n");
    assert_eq!(code, Some(0), "{drawn}");
    assert!(drawn.contains(question), "{drawn}");
    assert!(drawn.contains("nothing was changed"), "{drawn}");
    assert!(!two.runs("shop"));
    two.refused("shop", "market", &["lint", "--to-start"]);
    let Said(code, drawn) = two.typed("shop", &["up", "web"], "y");
    assert_eq!(code, Some(0), "{drawn}");
    assert!(drawn.contains(question), "{drawn}");
    two.refused("market", "shop", &["lint", "--to-start"]);
}
