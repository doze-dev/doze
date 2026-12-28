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
