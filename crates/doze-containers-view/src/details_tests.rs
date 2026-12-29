#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use crate::container::tests::container;
use doze_containers_proto::control::ContainerPhase;

macro_rules! json {
    ($v:expr) => {
        serde_json::from_value($v).unwrap()
    };
}

#[test]
fn a_name_is_secret_by_a_whole_part_never_by_a_word_inside_another() {
    for (name, secret) in [
        ("POSTGRES_PASSWORD", true),
        ("db_password", true),
        ("GITHUB_TOKEN", true),
        ("AWS_SECRET_ACCESS_KEY", true),
        ("STRIPE_API_KEY", true),
        ("APIKEY", true),
        ("BASIC_AUTH", true),
        ("MONKEY", false),
        ("MYSQL_PWD", true),
        ("PWD", false),
        ("OLDPWD", false),
        ("GITHUB_PAT", true),
        ("PATH", false),
        ("JWT", true),
        ("PASSAGE_ID", false),
        ("NODE_ENV", false),
        ("PATH", false),
        ("PWD", false),
    ] {
        assert_eq!(secret_name(name), secret, "{name}");
    }
}

#[test]
fn a_secret_value_and_an_addresss_password_are_masked_and_nothing_else() {
    let mut c = container("api", ContainerPhase::Running);
    c.request.env = [
        "NODE_ENV=production",
        "POSTGRES_PASSWORD=s3cret",
        "DATABASE_URL=postgres://app:s3cret@db:5432/app",
        "CACHE_URL=redis://cache:6379",
        "EMPTY_TOKEN=",
        "HOME_DIR",
    ]
    .map(str::to_owned)
    .to_vec();
    let env = details(&c, None).env;
    let said: Vec<(&str, &str, bool)> = env
        .iter()
        .map(|e| (e.name.as_str(), e.masked.as_str(), e.secret()))
        .collect();
    assert_eq!(
        said,
        [
            ("NODE_ENV", "production", false),
            ("POSTGRES_PASSWORD", MASK, true),
            ("DATABASE_URL", "postgres://app:••••••••@db:5432/app", true),
            ("CACHE_URL", "redis://cache:6379", false),
            ("EMPTY_TOKEN", "", false),
            ("HOME_DIR", "taken from the shell that made it", false),
        ]
    );
    assert_eq!(env[1].value, "s3cret", "the value is kept for Reveal");
}

#[test]
fn only_what_was_given_is_said() {
    let c = container("plain", ContainerPhase::Running);
    let d = details(&c, None);
    assert_eq!(d.command, None, "the image's own command is not guessed");
    assert!(d.env.is_empty() && d.mounts.is_empty());
    assert_eq!(d.restart, None, "never restarting is the default");
    assert_eq!(d.networks.as_deref(), Some("the default bridge"));
}

#[test]
fn command_mounts_networks_and_restart_read_plainly() {
    let mut c = container("api", ContainerPhase::Running);
    c.request.entrypoint = Some(vec!["docker-entrypoint.sh".into()]);
    c.request.command = Some(vec![
        "node".into(),
        "server.js".into(),
        "--name".into(),
        "it's me".into(),
    ]);
    c.request.mounts = json!(serde_json::json!([
        {"Bind": {"source": "/Users/you/code/blog", "target": "/app", "read_only": false, "propagation": null}},
        {"Bind": {"source": "/etc/hosts", "target": "/etc/hosts", "read_only": true, "propagation": null}},
        {"Tmpfs": {"target": "/tmp", "size_bytes": 0, "mode": 0, "read_only": false}},
        {"Volume": {"name": "data", "target": "/data", "read_only": false, "nocopy": false, "subpath": null}},
    ]));
    c.request.network_mode = json!(serde_json::json!({"Named": "blog_default"}));
    c.request.extra_networks = vec!["proxy".into()];
    for (policy, said) in [
        (serde_json::json!("Always"), "always"),
        (
            serde_json::json!("UnlessStopped"),
            "always, unless someone stopped it",
        ),
        (
            serde_json::json!({"OnFailure": {"max_retries": 0}}),
            "when it fails",
        ),
        (
            serde_json::json!({"OnFailure": {"max_retries": 5}}),
            "when it fails, at most 5 times",
        ),
    ] {
        c.request.restart = json!(policy);
        assert_eq!(details(&c, None).restart.as_deref(), Some(said));
    }
    let d = details(&c, Some("/Users/you"));
    assert_eq!(
        d.command.as_deref(),
        Some(r"docker-entrypoint.sh node server.js --name 'it'\''s me'")
    );
    assert_eq!(
        d.mounts,
        [
            "~/code/blog → /app",
            "/etc/hosts → /etc/hosts · read-only",
            "scratch space in memory → /tmp",
        ],
        "the volumes are Reach it's"
    );
    assert_eq!(d.networks.as_deref(), Some("blog_default, proxy"));
}

/// A secret under a plain name: by how it begins, or by the name it has inside the value.
#[test]
fn a_secret_inside_a_value_is_masked_and_the_rest_is_read() {
    let hidden = |value: &str| env(&format!("SETTINGS={value}")).masked;
    let m = MASK;
    for (value, shown) in [
        ("sk_live_51H8", m.to_owned()),
        ("ghp_abcdef", m.to_owned()),
        ("eyJhbGci.eyJzdWIi.c2ln", m.to_owned()),
        (
            "Server=db;User Id=sa;Password=s3cret!;Encrypt=no",
            format!("Server=db;User Id=sa;Password={m};Encrypt=no"),
        ),
        (
            "host=db password='a b' user=x",
            format!("host=db password={m} user=x"),
        ),
        ("Uid=root;Pwd=s3cret", format!("Uid=root;Pwd={m}")),
        (
            "https://x.dev/?token=abc&page=2",
            format!("https://x.dev/?token={m}&page=2"),
        ),
        (
            "-Xmx512m -Dfile.encoding=UTF-8",
            "-Xmx512m -Dfile.encoding=UTF-8".to_owned(),
        ),
        ("password=", "password=".to_owned()),
        ("a=b=c", "a=b=c".to_owned()),
    ] {
        assert_eq!(hidden(value), shown);
    }
}
