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
    // Each detail as the person reads it (the JSON array's strings, never its escaped text: a Windows path's
    // backslashes are doubled there), and the path as doctor shows one: no verbatim `\\?\` prefix.
    let more: Vec<&str> = said[0]["more"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m.as_str())
        .collect();
    let folder = doze_doctor::shown(&aside);
    assert!(detail.contains("safe to delete once checked"), "{detail}");
    assert!(!detail.contains(&folder), "no path in the line: {detail}");
    assert!(
        more.iter().any(|m| m.ends_with(&folder))
            && more.iter().any(|m| m.contains("20261129T141500Z")),
        "{more:?}"
    );
    assert!(more.iter().all(|m| !m.contains(r"\\?\")), "{more:?}");
    // The whole report, JSON and text, as a person gets it: no path anywhere shows a verbatim prefix (on Windows the
    // folders here are canonical, so this is where one would show).
    assert!(!ran.stdout.contains(r"\\\\?\\"), "{}", ran.stdout);
    let text = fixture::run(&sb, &host, Terminals::default(), false, &["doctor"]);
    assert!(
        !text.stdout.contains(r"\\?\") && !text.stderr.contains(r"\\?\"),
        "{}{}",
        text.stdout,
        text.stderr
    );
    assert!(
        !checks.iter().any(|c| c["name"] == "leftovers: state"),
        "not an orphan: {}",
        ran.stdout
    );
    assert!(aside.exists(), "look only");
}
