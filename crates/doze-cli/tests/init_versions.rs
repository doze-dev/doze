//! `doze init` writes each module's version so the config reads it back: a whole number bare (`version = 16`), any
//! other quoted (`version = "11.4"`). A bare `11.4` is refused (DZ0308: a number drops trailing zeros). An image no
//! module declares (mongo) becomes a `service` block that runs the image as a container.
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
        ("mariadb", "mariadb", 3306, "11.4"),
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
        r#"{"namespaces":{"doze":{"modules":{"mariadb":{},"postgres":{},"valkey":{}}}}}"#,
    )
    .unwrap();
}

#[test]
fn a_version_that_is_not_a_whole_number_is_written_quoted() {
    let sb = fixture::Sandbox::new("init-versions");
    registry(&sb);
    std::fs::write(
        sb.project().join("compose.yaml"),
        "services:\n  db:\n    image: postgres:16\n  cache:\n    image: redis:7\n  legacy:\n    image: mariadb:11\n",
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
    assert!(dry.stdout.contains("module mariadb"), "{}", dry.stdout);
    assert!(
        dry.stdout.contains("version = \"11.4\""),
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
    assert!(text.contains("version = \"11.4\""), "{text}");
}

#[test]
fn an_image_no_module_declares_becomes_a_service() {
    let sb = fixture::Sandbox::new("init-mongo");
    registry(&sb);
    std::fs::write(
        sb.project().join("compose.yaml"),
        "services:\n  db:\n    image: postgres:16\n  mongo:\n    image: mongo:7\n",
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
    assert!(dry.stdout.contains("service \"mongo\""), "{}", dry.stdout);
    assert!(dry.stdout.contains("module postgres"), "{}", dry.stdout);

    let wrote = fixture::run(&sb, &host, Terminals::default(), true, &["init"]);
    assert_eq!(wrote.code, 0, "{}{}", wrote.stdout, wrote.stderr);
}
