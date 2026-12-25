//! `doze migrate` of a block that changed since the daemon started takes a restart of the daemon first. A doze.hcl the
//! new daemon would refuse is refused before that: the daemon runs on, and is not asked to move anything.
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

#[test]
fn migrate_refuses_a_file_the_new_daemon_would_not_load_before_it_stops_anything() {
    if !setup::sockets() {
        return;
    }
    let (sb, host, daemon) =
        setup::prepare(&["project shop".to_owned(), "daemon migrate".to_owned()]);
    let daemon = daemon.unwrap();
    let config = sb.project().join("doze.hcl");
    // The daemon started with another db than the file has now.
    let key = doze_projects::StackKey::for_config(&sb.home(), &config);
    let was = r#"{"db":{"kind":"module","type":"recorddb","fp":"another"}}"#;
    std::fs::write(key.run_dir().join("blocks.json"), was).unwrap();
    let file = std::fs::read_to_string(&config).unwrap();
    let on = |name: &str| format!("app \"{name}\" {{\n  run  = \"true\"\n  port = 7713\n}}\n");
    std::fs::write(&config, format!("{file}\n{}{}", on("a"), on("b"))).unwrap();
    for args in [&["migrate", "db"][..], &["migrate", "--dry-run", "db"]] {
        let r = fixture::run(&sb, &host, Terminals::default(), false, args);
        assert_eq!(r.code, 5, "{args:?}\n{}\n{}", r.stdout, r.stderr);
        for words in ["port conflict", "nothing was stopped"] {
            assert!(r.stderr.contains(words), "{args:?}: {}", r.stderr);
        }
    }
    let asked: Vec<String> = daemon.requests().into_iter().map(|r| r.op).collect();
    assert!(!asked.iter().any(|op| op == "migrate"), "{asked:?}");
}
