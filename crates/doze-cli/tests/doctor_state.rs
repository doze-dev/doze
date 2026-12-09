//! doctor's look at state folders (#186): a folder adoption set aside is said, with its path and when, as safe to
//! delete once checked, and never as a project or an orphan.
#![allow(
    dead_code,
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
fn doctor_lists_a_set_aside_folder_look_only() {
    let (sb, host, _) = setup::prepare(&["project bare".to_owned()]);
    let new = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    let aside = sb
        .home()
        .join("projects")
        .join(format!("{}.replaced-20261129T141500Z", new.slug()));
    let config = sb.project().join("doze.hcl").display().to_string();
    doze_projects::update(&aside, |p| p.config = config).unwrap();
    let ran = fixture::run(
        &sb,
        &host,
        Terminals::default(),
        false,
        &["--json", "doctor"],
    );
    let v: serde_json::Value = serde_json::from_str(&ran.stdout).unwrap();
    let checks = v["data"]["checks"].as_array().unwrap();
    let said: Vec<&serde_json::Value> = checks
        .iter()
        .filter(|c| c["name"] == "leftovers: set aside")
        .collect();
    assert_eq!(said.len(), 1, "{}", ran.stdout);
    // The line says what it is; the folder and when it was set aside are its details.
    let detail = said[0]["detail"].as_str().unwrap();
    let more = said[0]["more"].to_string();
    assert!(detail.contains("safe to delete once checked"), "{detail}");
    assert!(
        !detail.contains(&aside.display().to_string()),
        "no path in the line: {detail}"
    );
    assert!(
        more.contains(&aside.display().to_string()) && more.contains("20261129T141500Z"),
        "{more}"
    );
    assert!(
        !checks.iter().any(|c| c["name"] == "leftovers: state"),
        "not an orphan: {}",
        ran.stdout
    );
    assert!(aside.exists(), "look only");
}
