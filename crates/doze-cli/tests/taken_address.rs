//! Two projects that want the same port, with names off: the second gets nothing of the first's. No command gives out the
//! address or runs a program that would use it, and each says who has it. Real daemons in a doze home of their own.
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

use std::path::Path;
use two::{Said, Two};

use std::net::TcpListener;

/// The same project's tasks and apps by every way a block is told where another is.
fn told(stack: &str, db: &str, port: u16, ran: &Path) -> String {
    let ran = ran.display();
    format!(
        r#"stack = "{stack}"

service "db" {{
  run   = "echo up; exec sleep 600"
  port  = {port}
  ready = log("up")
  url   = "postgres://app@$HOST:$PORT/app"
{db}}}

task "plain" {{
  run    = "echo plain $DATABASE_URL >> {ran}"
  manual = true
  env    = {{ DATABASE_URL = service.db.url }}
}}

task "lazy" {{
  run    = "echo lazy $DATABASE_URL >> {ran}"
  manual = true
  env    = {{ DATABASE_URL = service.db.url }}
  after  = [lazy(service.db)]
}}

app "web" {{
  run    = "echo web $DATABASE_URL >> {ran}; exec sleep 600"
  env    = {{ DATABASE_URL = service.db.url }}
  after  = [lazy(service.db)]
}}

output "db_url" {{ value = service.db.url }}
"#
    )
}

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

fn hcl(stack: &str, port: u16, ran: &Path) -> String {
    format!(
        r#"stack = "{stack}"

service "db" {{
  run  = "exec sleep 600"
  port = {port}
  url  = "postgres://app@$HOST:$PORT/app"
}}

output "db_url" {{ value = service.db.url }}
output "word" {{ value = "plain" }}

task "migrate" {{
  run    = "echo $DATABASE_URL >> {ran}"
  manual = true
  env    = {{ DATABASE_URL = service.db.url }}
}}
"#,
        ran = ran.display()
    )
}

/// Neither a task nor an app is started with the address, whether it waits for db or not, and each is once nobody else is
/// there.
#[test]
fn what_does_not_wait_for_it_is_not_started_with_the_address_either() {
    if !setup::sockets() {
        return;
    }
    let two = Two::on(two::ENGINE);
    let (port, ran) = (free_port(), two.config("shop").with_file_name("ran"));
    // A person cannot wake web while db is switched off, but doze starts it.
    for (what, db, start) in [
        ("on", "", "wake"),
        ("switched off", "  enabled = false\n", "restart"),
    ] {
        let _ = std::fs::remove_file(&ran);
        std::fs::write(two.config("shop"), told("shop", db, port, &ran)).unwrap();
        let other = TcpListener::bind(("127.0.0.1", port)).unwrap();
        let held = format!("127.0.0.1:{port} is held by ");
        for args in [
            &["task", "plain"][..],
            &["task", "lazy"],
            &[start, "web"],
            &["restart", "web"],
            &["output", "db_url"],
        ] {
            let Said(code, said) = two.doze("shop", args);
            assert_ne!(code, Some(0), "{what}, {args:?}: {said}");
            assert!(said.contains(&held), "{what}, {args:?}: {said}");
            assert!(!said.contains("postgres://"), "{what}, {args:?}: {said}");
        }
        assert!(!ran.exists(), "{what}: a program was run");
        // Nothing gives a program the address of one that is switched off, so nothing stops for it.
        let Said(code, said) = two.doze("shop", &["run", "--env", "--", "true"]);
        assert_eq!(code == Some(0), start == "restart", "{what}: {said}");

        // Without a daemon too nobody is told that it is db's.
        two.ok("shop", &["down"]);
        let status = two.ok("shop", &["status"]);
        let db = status.lines().find(|l| l.contains(" db ")).unwrap();
        match start {
            "wake" => assert!(db.contains("stopped") && db.contains(&held), "{status}"),
            _ => assert!(db.contains("paused"), "{status}"),
        }

        drop(other);
        assert!(!two.ok("shop", &["status"]).contains("is held by"));
        let url = format!("postgres://app@127.0.0.1:{port}/app");
        let args = [&["task", "lazy"][..], &["task", "plain"], &[start, "web"]];
        for (args, name) in args.into_iter().zip(["lazy", "plain", "web"]) {
            two.ok("shop", args);
            let line = format!("{name} {url}");
            let has = || std::fs::read_to_string(&ran).is_ok_and(|t| t.contains(&line));
            assert!(soon(has), "{what}: no {line:?}");
        }
        assert!(two.ok("shop", &["output", "db_url"]).contains(&url));
        two.ok("shop", &["down"]);
    }
}

fn soon(mut is: impl FnMut() -> bool) -> bool {
    let from = std::time::Instant::now();
    while !is() {
        if from.elapsed() > std::time::Duration::from_secs(20) {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    true
}

/// The person has the project's dev server open in another terminal: `doze run` runs, and says so. A database of the project
/// is another thing.
#[test]
fn an_app_that_the_person_runs_by_hand_stops_no_run() {
    if !setup::sockets() {
        return;
    }
    let two = Two::on(two::ENGINE);
    let port = free_port();
    let block = |kind: &str| {
        let direct = if kind == "app" {
            "  direct = true\n"
        } else {
            ""
        };
        format!(
            "stack = \"shop\"\n{kind} \"web\" {{\n  run = \"exec sleep 600\"\n  port = {port}\n{direct}}}\napp \"api\" {{\n  run = \"exec sleep 600\"\n  port = {}\n}}\n",
            free_port()
        )
    };
    let _by_hand = TcpListener::bind(("127.0.0.1", port)).unwrap();
    for (kind, runs) in [("app", true), ("service", false)] {
        std::fs::write(two.config("shop"), block(kind)).unwrap();
        for args in [&["run", "--", "env"][..], &["run", "--env", "--", "env"]] {
            let Said(code, said) = two.doze("shop", args);
            assert_eq!(code == Some(0), runs, "{kind} {args:?}: {said}");
            assert!(
                said.contains(&format!("127.0.0.1:{port} is held by ")),
                "{said}"
            );
            assert_eq!(said.contains("PATH="), runs, "{kind} {args:?}: {said}");
            assert!(!said.contains(&format!("//127.0.0.1:{port}")), "{said}");
            let left_out = runs && args.contains(&"--env");
            assert_eq!(
                said.contains("its variables are left out"),
                left_out,
                "{said}"
            );
        }
        two.ok("shop", &["down"]);
    }
}

/// api switched off, or not started, and run by hand on its port: what is told its address starts, and gets
/// it. A service there, a database for one, is somebody else's. What waits for one that `doze off` turned off is refused
/// for that, whoever is at the port.
#[test]
fn an_app_that_the_person_runs_by_hand_stops_no_start() {
    if !setup::sockets() {
        return;
    }
    let two = Two::on(two::ENGINE);
    let ran = two.config("shop").with_file_name("ran");
    // doze.hcl may not switch off an app that something needs, only a service; and at the port of a
    // service that `doze off` turned off doze listens still.
    for (kind, by_command, enabled) in [
        ("app", true, true),
        ("app", false, true),
        ("service", false, false),
    ] {
        let port = free_port();
        let _ = std::fs::remove_file(&ran);
        std::fs::write(two.config("shop"), by_hand(kind, enabled, port, &ran)).unwrap();
        if by_command {
            // A daemon to turn it off in.
            two.ok("shop", &["url", "api"]);
            two.ok("shop", &["off", "api"]);
        }
        let _by_hand = TcpListener::bind(("127.0.0.1", port)).unwrap();
        let held = format!("127.0.0.1:{port} is held by ");
        for (verb, name) in [
            ("restart", "lazy"),
            ("task", "tlazy"),
            ("restart", "plain"),
            ("task", "tplain"),
            ("task", "told"),
        ] {
            let what = format!("{kind}, by a command {by_command}, {name}");
            let Said(code, said) = two.doze("shop", &[verb, name]);
            let line = format!("{name} http://127.0.0.1:{port}");
            let has = || std::fs::read_to_string(&ran).is_ok_and(|t| t.contains(&line));
            if by_command && !name.contains("lazy") {
                assert!(said.contains("api is off"), "{what}: {said}");
                assert!(!said.contains(&held) && !has(), "{what}: {said}");
            } else if kind == "app" {
                assert_eq!(code, Some(0), "{what}: {said}");
                assert!(soon(has), "{what}: no {line:?}");
            } else {
                assert_ne!(code, Some(0), "{what}: {said}");
                assert!(said.contains(&held) && !has(), "{what}: {said}");
            }
        }
        two.ok("shop", &["down"]);
    }
}

/// api, and an app and a task for each way of being told where it is.
fn by_hand(kind: &str, on: bool, port: u16, ran: &Path) -> String {
    let its = if kind == "app" {
        "direct = true"
    } else {
        "url = \"http://$HOST:$PORT\""
    };
    let ran = ran.display();
    let told = |block: &str, name: &str, after: &str| {
        let (manual, stays) = match block {
            "task" => ("  manual = true\n", ""),
            _ => ("", "; exec sleep 600"),
        };
        format!(
            "{block} \"{name}\" {{\n  run = \"echo {name} $API >> {ran}{stays}\"\n{manual}{after}  env = {{ API = {kind}.api.url }}\n}}\n"
        )
    };
    let (lazy, plain) = (
        format!("  after = [lazy({kind}.api)]\n"),
        format!("  after = [{kind}.api]\n"),
    );
    [
        format!(
            "stack = \"shop\"\n{kind} \"api\" {{\n  run = \"exec sleep 600\"\n  port = {port}\n  enabled = {on}\n  {its}\n}}\n"
        ),
        told("app", "lazy", &lazy),
        told("app", "plain", &plain),
        told("task", "told", ""),
        told("task", "tlazy", &lazy),
        told("task", "tplain", &plain),
    ]
    .concat()
}

/// A program at `::1` only: a client of `localhost` reaches it before doze's.
#[test]
fn who_is_only_at_the_other_loopback_counts_too() {
    let port = free_port();
    let Ok(_six) = TcpListener::bind(("::1", port)) else {
        return;
    };
    if !setup::sockets() {
        return;
    }
    let two = Two::on(two::ENGINE);
    let ran = two.config("shop").with_file_name("ran");
    std::fs::write(two.config("shop"), told("shop", "", port, &ran)).unwrap();
    for args in [&["url", "db"][..], &["task", "lazy"]] {
        let Said(code, said) = two.doze("shop", args);
        assert_ne!(code, Some(0), "{args:?}: {said}");
        assert!(
            said.contains(&format!("[::1]:{port} is held by ")),
            "{said}"
        );
    }
    assert!(!ran.exists());
}

#[test]
fn no_command_gives_an_address_that_another_project_answers_at() {
    if !setup::sockets() {
        return;
    }
    let two = Two::on(two::ENGINE);
    let (port, ran) = (free_port(), two.config("shop").with_file_name("ran"));
    for name in ["market", "shop"] {
        std::fs::write(two.config(name), hcl(name, port, &ran)).unwrap();
    }
    // market's daemon has the port, whatever its db does; shop's cannot have it.
    two.ok("market", &["status"]);
    two.ok("market", &["url", "db"]);
    let held = format!("127.0.0.1:{port} is held by market's db");
    let write = format!("echo ran >> {}", ran.display());
    for args in [
        &["env"][..],
        &["env", "db"],
        &["env", "--dotenv"],
        &["env", "--json"],
        &["url", "db"],
        &["output", "db_url"],
        &["output", "--raw", "db_url"],
        &["connect", "db"],
        &["run", "--env", "--", "sh", "-c", &write],
        &["run", "--", "sh", "-c", &write],
        &["task", "migrate"],
    ] {
        let Said(code, said) = two.doze("shop", args);
        assert_ne!(code, Some(0), "{args:?}: {said}");
        assert!(said.contains(&held), "{args:?}: {said}");
        assert!(!said.contains("postgres://"), "{args:?}: {said}");
    }
    assert!(!ran.exists(), "a program was run");
    let all = two.ok("shop", &["output"]);
    assert!(
        all.contains(&format!("db_url = <{held}>")) && all.contains("word   = plain"),
        "{all}"
    );
    let status = two.ok("shop", &["status", "--json"]);
    assert!(
        status.contains(&held) && !status.contains("\"url\"") && !status.contains("\"endpoint\""),
        "{status}"
    );

    // Once the port is free the same commands do, with nothing said to doze in between.
    two.ok("market", &["down"]);
    let url = format!("postgres://app@127.0.0.1:{port}/app");
    assert!(two.ok("shop", &["url", "db"]).contains(&url));
    two.ok("shop", &["run", "--env", "--", "sh", "-c", &write]);
    assert!(ran.exists());
}
