//! `doze status` says when the stack's daemon runs an older doze, from what the daemon said in its hello: the same
//! field and the same verdict (doze-control `skew`) as the app's banner.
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

fn status(script: &str, json: bool) -> String {
    let lines: Vec<String> = [
        "project bare".to_owned(),
        format!("daemon {script}"),
        "now 2026-10-10T09:15:00Z".to_owned(),
        "env TZ=UTC".to_owned(),
    ]
    .into();
    let (sb, host, _daemon) = setup::prepare(&lines);
    let args: &[&str] = if json {
        &["--json", "status"]
    } else {
        &["status"]
    };
    let ran = fixture::run(&sb, &host, Terminals::default(), false, args);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    ran.stdout
}

#[test]
fn an_older_daemon_is_named_in_the_table_and_the_json() {
    if !setup::sockets() {
        return;
    }
    let own = doze_cli::ctx::build();
    let want = doze_control::skew::daemon_skew(
        Some(&doze_control::Build {
            version: "v0.1.0".into(),
            protocol: 1,
            commit: String::new(),
        }),
        &own,
        "this doze's",
    )
    .unwrap();
    let table = status("shop-older", false);
    assert!(table.contains(&want.text), "{table}");
    assert!(table.contains("doze down && doze up"), "{table}");
    let json: serde_json::Value = serde_json::from_str(&status("shop-older", true)).unwrap();
    let d = &json["data"]["daemon"];
    assert_eq!(d["skew"]["version"], "v0.1.0", "{json}");
    assert_eq!(d["skew"]["text"], want.text.as_str());
    let same = status("shop", false);
    assert!(!same.contains("older"), "{same}");
    let json: serde_json::Value = serde_json::from_str(&status("shop", true)).unwrap();
    assert!(json["data"]["daemon"].get("skew").is_none(), "{json}");
}
