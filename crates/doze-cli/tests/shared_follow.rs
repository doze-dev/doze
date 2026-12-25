//! `doze status -w` and `doze logs -f` of a project with a shared container: what happens to that comes from the daemon
//! that runs it, while the project's own says nothing.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use std::time::Duration;

/// `doze <args>`, ended by Ctrl-C once the shared container's daemon has said its part.
fn followed(args: &[&str]) -> String {
    let lines = [
        "project bare",
        "daemon shared-user-follow",
        "shared shared-owner-follow",
        "now 2026-12-04T09:00:00Z",
    ];
    let (sb, host, _daemon) = setup::prepare(&lines.map(str::to_owned));
    let interrupt = host.interrupt.clone();
    let stop = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        interrupt.raise();
    });
    let r = fixture::run(&sb, &host, Terminals::default(), false, args);
    stop.join().unwrap();
    assert_eq!(r.code, 0, "{}", r.stderr);
    r.stdout
}

#[test]
fn the_table_is_drawn_again_when_the_shared_container_sleeps() {
    if !setup::sockets() {
        return;
    }
    let drawn = followed(&["status", "-w"]);
    let rows: Vec<&str> = drawn.lines().filter(|l| l.contains(" db ")).collect();
    assert!(rows.len() >= 2, "{drawn}");
    assert!(rows[0].contains("awake"), "{drawn}");
    assert!(rows[rows.len() - 1].contains("asleep"), "{drawn}");
}

#[test]
fn its_lines_are_followed_under_the_blocks_name() {
    if !setup::sockets() {
        return;
    }
    let all = followed(&["logs", "-f"]);
    assert!(all.contains("db  │ err shutting down"), "{all}");
    let one = followed(&["logs", "-f", "db"]);
    assert!(one.contains("err shutting down"), "{one}");
}
