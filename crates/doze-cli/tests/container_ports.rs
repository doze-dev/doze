//! A container's `port "web"`, from a real daemon to every command that says where things are: with the stack down and up, of
//! its own and shared, on 127.0.0.1. Nothing is woken: the engine here is a scripted one that makes no container.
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

use serde_json::Value;
use two::{Said, Two};

/// `project` with one container that takes messages at its port and has a page beside it, at `web`.
fn queue(two: &Two, project: &str, web: u16, shared: bool) {
    let port = two.1;
    let hcl = format!(
        "stack = \"{project}\"\ndefaults {{\n  names = false\n}}\ncontainer \"queue\" {{\n  image = \"postgres:18\"\n  port = {port}\n  url = \"amqp://$HOST:$PORT\"\n  shared = {shared}\n  port \"web\" {{ port = {web} }}\n}}\n"
    );
    std::fs::write(two.config(project), hcl).unwrap();
}

/// What `doze <args>` prints, without what it says beside that.
fn printed(two: &Two, args: &[&str]) -> String {
    let out = two.command("shop", args).output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn service(two: &Two, project: &str) -> Value {
    let said = two
        .command(project, &["--json", "status"])
        .output()
        .unwrap();
    let all: Value = serde_json::from_slice(&said.stdout).unwrap();
    all["data"]["services"][0].clone()
}

#[test]
fn every_command_says_where_the_page_is() {
    if !setup::sockets() {
        return;
    }
    for shared in [false, true] {
        let two = Two::new();
        let free = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let web = free.local_addr().unwrap().port();
        drop(free);
        queue(&two, "shop", web, shared);
        let page = format!("http://127.0.0.1:{web}");
        if !shared {
            // Down, as doze.hcl has it.
            let v = service(&two, "shop");
            assert_eq!(v["ports"][0]["url"], page.as_str(), "{v}");
            assert_eq!(v["openUrl"], page.as_str(), "{v}");
        }
        assert_eq!(printed(&two, &["url", "queue.web"]), page);
        assert_eq!(
            printed(&two, &["url", "queue"]),
            format!("amqp://127.0.0.1:{}", two.1)
        );
        // Up, as its daemon has it.
        let v = service(&two, "shop");
        assert_eq!(v["ports"][0]["name"], "web", "{v}");
        assert_eq!(v["ports"][0]["address"], format!("127.0.0.1:{web}"), "{v}");
        assert_eq!(v["openUrl"], page.as_str(), "{v}");
        let table = two.ok("shop", &["status"]);
        let row = table.lines().find(|l| l.trim_start().starts_with("web"));
        assert!(
            row.is_some_and(|r| r.contains(&format!("127.0.0.1:{web}"))),
            "{table}"
        );
        let mut open = two.command("shop", &["open", "--console", "queue"]);
        let open = open.env("SSH_TTY", "/dev/none").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&open.stdout).trim(), page);
        let Said(code, no) = two.doze("shop", &["url", "queue.ui"]);
        assert_ne!(code, Some(0));
        assert!(
            no.contains("queue has no port called ui") && no.contains("queue.web"),
            "{no}"
        );
    }
}
