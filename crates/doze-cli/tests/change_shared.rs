//! Two projects ask for one shared container with other settings: `doze up` of the second changes nothing that the first
//! has before somebody said so, and `--change-shared` says it. Real daemons in a doze home of their own, and a scripted
//! containers engine; no container is woken.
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
        "#!/bin/sh\nexport DOZE_UNDER_TEST=1 HOME={home} DOZE_HOME={home} DOZE_CONTAINERS_RUN={run} DOZE_ZONE=off\ncase \"$*\" in\n*/shop/doze.hcl*) (cd {folder} && {doze} up web) >/dev/null 2>&1 </dev/null || exit 9 ;;\nesac\nexec {doze} \"$@\"\n",
        home = q(two.0.home()),
        run = q(two.0.home().join("containers/run")),
        folder = q(market.parent().unwrap().to_owned()),
        doze = q(PathBuf::from(fixture::program::BUILT)),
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

/// What a program reads of the refusal, for its own question.
fn differs(said: &str) -> serde_json::Value {
    let v: serde_json::Value = serde_json::from_str(said.trim()).unwrap();
    v["error"]["differs"].clone()
}

/// The yes of a program that asked a person itself covers what it showed them: who came since is not among it.
#[test]
fn a_yes_does_not_cover_who_came_after_the_question() {
    if !setup::sockets() {
        return;
    }
    let two = Two::new();
    two.ok("market", &["up", "web"]);
    let up = ["--json", "-y", "up", "web"];
    let shown = differs(&two.refused("shop", "market", &up));
    two.write("wiki", "one-secret");
    two.ok("wiki", &["up", "web"]);
    let with = |shown: &serde_json::Value| {
        let mut all = up.map(str::to_owned).to_vec();
        all.extend(["--change-shared-as".into(), shown.to_string()]);
        all
    };
    let args = with(&shown);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let Said(code, said) = two.doze("shop", &args);
    assert_ne!(code, Some(0), "{said}");
    let now = differs(&said);
    let users = now[0]["projects"].as_array().unwrap();
    let users: Vec<&str> = users.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(users, ["market", "wiki"]);
    assert!(!two.runs("shop"));
    two.ok("market", &["lint", "--to-start"]);
    let args = with(&now);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    two.ok("shop", &args);
    let Said(code, said) = two.doze("wiki", &["lint", "--to-start"]);
    assert_ne!(code, Some(0));
    assert!(said.contains("market and shop use the shared"), "{said}");
}

/// A volume that is not named any more: the only project is told, and with another one the question says it.
#[test]
fn the_data_it_loses_sight_of_is_said() {
    if !setup::sockets() {
        return;
    }
    let two = Two::new();
    let volume = |name: &str| format!("  volume \"{name}\" {{ path = \"/data\" }}\n");
    two.write_with("market", "one-secret", &volume("data"));
    let first = two.ok("market", &["up", "web"]);
    assert!(!first.contains("starts without"), "{first}");
    two.write_with("market", "one-secret", &volume("store"));
    let without = "starts without what is in volume \"data\", which stays and is not used";
    for args in [&["up", "web", "--dry-run"][..], &["up", "web"]] {
        let said = two.ok("market", args);
        assert!(said.contains(without), "{args:?}: {said}");
        assert!(
            said.contains("to have it back, write volume \"data\" { path = \"/data\" }"),
            "{said}"
        );
    }
    two.write_with("shop", "one-secret", &volume("data"));
    let Said(code, said) = two.doze("shop", &["up", "web"]);
    assert_ne!(code, Some(0));
    assert!(
        said.contains("starts without what is in volume \"store\""),
        "{said}"
    );
    assert!(!said.contains("keeps its volumes"), "{said}");
    let Said(_, said) = two.doze("shop", &["--json", "up", "web"]);
    assert_eq!(
        differs(&said)[0]["unseen"][0]["volume"],
        "shared.postgres-18.store"
    );
    let Said(_, drawn) = two.typed("shop", &["up", "web"], "n");
    assert!(drawn.contains("volume \"store\""), "{drawn}");
}

/// An image that cannot be had changes nothing for the others.
#[test]
fn an_image_that_is_not_there_is_no_change() {
    if !setup::sockets() {
        return;
    }
    let two = Two::new();
    two.ok("market", &["up", "web"]);
    let hcl = std::fs::read_to_string(two.config("shop")).unwrap();
    let typo = hcl.replace(
        "postgres:18\"",
        "postgres:81\"\n  shared_name = \"postgres-18\"",
    );
    std::fs::write(two.config("shop"), typo).unwrap();
    let Said(code, said) = two.doze("shop", &["up", "web", "--change-shared"]);
    assert_ne!(code, Some(0));
    for words in ["is not changed", "there is no such image"] {
        assert!(said.contains(words), "{words:?} in {said}");
    }
    assert!(!two.runs("shop"));
    two.ok("market", &["lint", "--to-start"]);
}
