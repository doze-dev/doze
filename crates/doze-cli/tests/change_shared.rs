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

use doze_projects::StackKey;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::process::Command;

/// The projects `market` and `shop` in one doze home, and the port of their container: one that is free here, for the
/// tests run side by side and names are off.
struct Two(fixture::Sandbox, u16);

impl Drop for Two {
    fn drop(&mut self) {
        let home = self.0.home();
        let keys = ["market", "shop"].map(|p| StackKey::for_config(&home, &self.config(p)));
        for key in keys.into_iter().chain([doze_projects::shared::key(&home)]) {
            if let Some(p) = doze_projects::daemon_pid(&key).filter(|p| p.alive) {
                let _ = doze_os::process::terminate(p.pid);
            }
        }
    }
}

/// What a run gave: its code, and stdout and stderr as one text.
struct Said(Option<i32>, String);

impl Two {
    fn new() -> Two {
        let free = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = free.local_addr().unwrap().port();
        let two = Two(setup::prepare(&[]).0, port);
        two.write("market", "one-secret");
        two.write("shop", "other-secret");
        two
    }

    fn config(&self, project: &str) -> PathBuf {
        self.0.root.join(project).join("doze.hcl")
    }

    fn write(&self, project: &str, password: &str) {
        let (config, port) = (self.config(project), self.1);
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        let hcl = format!(
            "stack = \"{project}\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n\ncontainer \"db\" {{\n  image  = \"postgres:18\"\n  port   = {port}\n  shared = true\n  env    = {{ POSTGRES_PASSWORD = \"{password}\" }}\n}}\n"
        );
        std::fs::write(config, hcl).unwrap();
    }

    fn command(&self, project: &str, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_doze"));
        c.args(args)
            .current_dir(self.config(project).parent().unwrap())
            .env("DOZE_HOME", self.0.home())
            .env("DOZE_CONTAINERS_RUN", self.0.root.join("run"))
            .env("DOZE_ZONE", "off")
            .env("DOZE_NO_UPDATE_NOTIFIER", "1")
            .env_remove("CI");
        c
    }

    /// `doze <args>` in the folder of `project`. It says no value of `env`, whatever it says.
    fn doze(&self, project: &str, args: &[&str]) -> Said {
        let out = self
            .command(project, args)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        let text = String::from_utf8_lossy(&text).into_owned();
        assert!(
            !text.contains("-secret"),
            "{args:?} says a password: {text}"
        );
        Said(out.status.code(), text)
    }

    fn ok(&self, project: &str, args: &[&str]) -> String {
        let Said(code, text) = self.doze(project, args);
        assert_eq!(code, Some(0), "{project}: doze {args:?}\n{text}");
        text
    }

    /// `doze <args>` in `project` is refused, and says who has it with what other setting.
    fn refused(&self, project: &str, other: &str, args: &[&str]) -> String {
        let Said(code, text) = self.doze(project, args);
        assert_ne!(code, Some(0), "{project}: doze {args:?}\n{text}");
        for words in [
            &format!("{other} uses the shared container"),
            "POSTGRES_PASSWORD",
            "doze up --change-shared",
            "shared_name",
        ] {
            assert!(text.contains(words), "{args:?}: {words:?} in {text}");
        }
        text
    }

    fn runs(&self, project: &str) -> bool {
        let key = StackKey::for_config(&self.0.home(), &self.config(project));
        doze_projects::daemon_pid(&key).is_some_and(|p| p.alive)
    }
}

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

impl Two {
    /// `doze <args>` in `project` at a terminal, where the person types `answer`: its code, and what it drew.
    fn typed(&self, project: &str, args: &[&str], answer: &str) -> Said {
        let mut pty = doze_os::pty::open().unwrap();
        let mut cmd = self.command(project, args);
        cmd.stdin(pty.terminal.try_clone().unwrap())
            .stdout(pty.terminal.try_clone().unwrap())
            .stderr(pty.terminal.try_clone().unwrap());
        pty.controller
            .write_all(format!("{answer}\n").as_bytes())
            .unwrap();
        let mut child = cmd.spawn().unwrap();
        drop(cmd);
        drop(pty.terminal);
        let reader = std::thread::spawn(move || {
            let (mut all, mut buf) = (Vec::new(), [0u8; 4096]);
            while let Ok(n @ 1..) = pty.controller.read(&mut buf) {
                all.extend_from_slice(&buf[..n]);
            }
            all
        });
        let code = child.wait().unwrap().code();
        let drawn = String::from_utf8_lossy(&reader.join().unwrap()).into_owned();
        Said(code, drawn)
    }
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
