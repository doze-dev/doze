//! `doze init` writes each module's version so the config reads it back: a whole number bare (`version = 16`), any
//! other quoted (`version = "2.7"`). A bare `2.7` is refused (DZ0308: a number drops trailing zeros), and init wrote
//! one for a Compose project using mongo, which ferret (default version 2.7) is found for.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;

use doze_cli::Terminals;

/// A registry of three modules a Compose file's images find, each with the default version its `meta.yaml` names.
fn registry(sb: &fixture::Sandbox) {
    let reg = sb.registry();
    let modules = [
        ("ferret", "mongo", 27017, "2.7"),
        ("postgres", "postgres", 5432, "16"),
        ("valkey", "redis", 6379, "9"),
    ];
    for (m, image, port, version) in modules {
        let dir = reg.join("doze").join(m);
        std::fs::create_dir_all(&dir).unwrap();
        let idx = fixture::index_for(m, &[("0.3.0", 2, "")]);
        std::fs::write(dir.join("index.yaml"), fixture::index_text(&idx)).unwrap();
        std::fs::write(
            dir.join("meta.yaml"),
            format!(
                "title: {m}\ntagline: {m}\ncategory: database\nengine: {m}\nport: {port}\nexample: x\n\
                 exampleLabel: {m}\ndefaultVersion: \"{version}\"\ndetect:\n    images: [{image}]\n"
            ),
        )
        .unwrap();
    }
    std::fs::write(
        reg.join("index.json"),
        r#"{"namespaces":{"doze":{"modules":{"ferret":{},"postgres":{},"valkey":{}}}}}"#,
    )
    .unwrap();
}

#[test]
fn a_version_that_is_not_a_whole_number_is_written_quoted() {
    let sb = fixture::Sandbox::new("init-versions");
    registry(&sb);
    std::fs::write(
        sb.project().join("compose.yaml"),
        "services:\n  db:\n    image: postgres:16\n  cache:\n    image: redis:7\n  mongo:\n    image: mongo:7\n",
    )
    .unwrap();
    let host = fixture::FakeHost::default();

    let dry = fixture::run(
        &sb,
        &host,
        Terminals::default(),
        true,
        &["init", "--dry-run"],
    );
    assert_eq!(dry.code, 0, "{}{}", dry.stdout, dry.stderr);
    assert!(dry.stdout.contains("module ferret"), "{}", dry.stdout);
    assert!(
        dry.stdout.contains("version = \"2.7\""),
        "a fraction is quoted: {}",
        dry.stdout
    );
    assert!(
        dry.stdout.contains("version = 9"),
        "a whole number stays bare: {}",
        dry.stdout
    );

    // Written, the file is one doze reads.
    let wrote = fixture::run(&sb, &host, Terminals::default(), true, &["init"]);
    assert_eq!(wrote.code, 0, "{}{}", wrote.stdout, wrote.stderr);
    let text = std::fs::read_to_string(sb.project().join("doze.hcl")).unwrap();
    assert!(text.contains("version = \"2.7\""), "{text}");
}
