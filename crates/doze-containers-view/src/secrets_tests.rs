#![allow(clippy::unwrap_used)]
use super::*;
use serde_json::json;

#[test]
fn a_name_is_secret_by_a_part_or_by_how_one_ends() {
    for name in [
        "POSTGRES_PASSWORD",
        "db_password",
        "GITHUB_TOKEN",
        "AWS_SECRET_ACCESS_KEY",
        "STRIPE_API_KEY",
        "APIKEY",
        "BASIC_AUTH",
        "MYSQL_PWD",
        "GITHUB_PAT",
        "JWT",
        "PGPASSWORD",
        "DBPASSWORD",
        "dbPassword",
        "accessToken",
        "clientsecret",
        "--requirepass",
    ] {
        assert!(secret_name(name), "{name}");
    }
    for name in [
        "MONKEY",
        "PWD",
        "OLDPWD",
        "PATH",
        "PASSAGE_ID",
        "NODE_ENV",
        "COMPASS",
        "hostname",
        "bypass",
    ] {
        assert!(!secret_name(name), "{name}");
    }
}

/// A secret under a plain name: by how it begins, or by the name it has inside the value.
#[test]
fn a_secret_inside_a_value_is_masked_and_the_rest_is_read() {
    let m = MASK;
    for (value, shown) in [
        ("sk_live_51H8", m.to_owned()),
        ("eyJhbGci.eyJzdWIi.c2ln", m.to_owned()),
        ("AIzaSyD-x", m.to_owned()),
        ("use SG.abc.def now", format!("use {m} now")),
        (
            "Server=db;User Id=sa;Password=s3cret!;Encrypt=no",
            format!("Server=db;User Id=sa;Password={m};Encrypt=no"),
        ),
        (
            "host=db password='a b' user=x",
            format!("host=db password={m} user=x"),
        ),
        (
            "host=db password = s3cret user=x",
            format!("host=db password = {m} user=x"),
        ),
        ("Uid=root;Pwd=s3cret", format!("Uid=root;Pwd={m}")),
        (
            "https://x.dev/?token=abc&page=2",
            format!("https://x.dev/?token={m}&page=2"),
        ),
        (
            r#"{"user":"app","password":"s3\"cr;et","port":5432}"#,
            format!(r#"{{"user":"app","password":{m},"port":5432}}"#),
        ),
        (
            r#"{\"password\": \"s3cret\", \"a\": 1}"#,
            format!(r#"{{\"password\": {m}, \"a\": 1}}"#),
        ),
        (
            "Authorization: Bearer abc.def",
            format!("Authorization: {m}"),
        ),
        (
            "curl -H 'Authorization: Basic YTpi' http://x",
            format!("curl -H 'Authorization: {m}' http://x"),
        ),
        ("a Bearer abc.def b", format!("a Bearer {m} b")),
        (
            "redis-server --requirepass s3cret --port 1",
            format!("redis-server --requirepass {m} --port 1"),
        ),
    ] {
        assert_eq!(masked("SETTINGS", value), shown);
    }
}

/// The password of every address, however it is written; of a web address the name too, which may be the token.
#[test]
fn the_password_of_each_address_is_masked() {
    let m = MASK;
    for (value, shown) in [
        (
            "redis://a:x@h1:6379,redis://b:y@h2/0",
            format!("redis://a:{m}@h1:6379,redis://b:{m}@h2/0"),
        ),
        (
            "mongodb://u:p@h1:27017,h2:27017/db",
            format!("mongodb://u:{m}@h1:27017,h2:27017/db"),
        ),
        (
            "postgres://app:s3/c#ret@db/app",
            format!("postgres://app:{m}@db/app"),
        ),
        (
            "app:s3cret@tcp(db:3306)/app",
            format!("app:{m}@tcp(db:3306)/app"),
        ),
        (
            "https://t0ken@github.com/x/y.git",
            format!("https://{m}@github.com/x/y.git"),
        ),
        (
            "https://t0ken:x-oauth-basic@github.com",
            format!("https://{m}@github.com"),
        ),
    ] {
        assert_eq!(masked("SETTINGS", value), shown);
    }
}

#[test]
fn what_holds_no_secret_is_left_as_it_is() {
    for value in [
        "",
        "-Xmx512m -Dfile.encoding=UTF-8",
        "password=",
        "a=b=c",
        "redis://cache:6379",
        "http://api:8080/users/me@example.com",
        "postgres://app@db/app",
        "nginx:1.29@sha256:0a1b",
        "git@github.com:x/y.git",
        "2026-12-07T11:50:01Z",
        "/a:/b:ro",
        "--password --host db",
        "é ü://ß",
        "://",
        "@:=",
    ] {
        assert_eq!(masked("SETTINGS", value), value);
    }
}

/// The full inspect: every place in it that may hold a secret, not the environment alone.
#[test]
fn a_document_hides_them_in_its_arguments_and_labels_too() {
    let shown = hidden(json!({
        "name": "api",
        "request": {
            "env": ["PGPASSWORD=a b;c", "PLAIN=ok"],
            "command": ["valkey-server", "--requirepass", "s3cret", "--password=s3cret", "--port", "1"],
            "entrypoint": ["sh", "-c", "export TOKEN=s3cret; run"],
            "labels": {"app.token": "s3cret", "db": "postgres://a:s3cret@h/x", "plain": "yes"},
            "memory": 1,
        }
    }));
    let m = MASK;
    assert_eq!(
        shown,
        json!({
            "name": "api",
            "request": {
                "env": [format!("PGPASSWORD={m}"), "PLAIN=ok"],
                "command": ["valkey-server", "--requirepass", m, format!("--password={m}"), "--port", "1"],
                "entrypoint": ["sh", "-c", format!("export TOKEN={m}; run")],
                "labels": {"app.token": m, "db": format!("postgres://a:{m}@h/x"), "plain": "yes"},
                "memory": 1,
            }
        })
    );
}

/// A file of variables may bring a line that is none: what stands before its `=` may be the secret then.
#[test]
fn a_line_of_the_environment_that_is_no_setting_is_hidden_whole() {
    let shown = hidden(json!({"request": {
        "env": ["bG9uZ2tleQ==", "s3cret=", "postgres://a:s3cret@h/x?ssl=on", "discovery.type=single-node"],
        "command": ["--maxmemory="],
    }}));
    assert_eq!(
        shown["request"],
        json!({"env": [MASK, MASK, MASK, "discovery.type=single-node"], "command": ["--maxmemory="]})
    );
}

/// MySQL's clients take the password against the flag. A port that is written so with another program is none.
#[test]
fn a_password_against_mysqls_flag_is_hidden_and_a_port_is_not() {
    for (text, shown) in [
        (
            "mysqladmin ping -uroot -ps3cret -h db",
            "mysqladmin ping -uroot -p•• -h db",
        ),
        (
            "/usr/bin/mariadb '-ps3cret' -e 'select 1'",
            "/usr/bin/mariadb '-p•• -e 'select 1'",
        ),
        ("sh -c 'mysql -p -e x'", "sh -c 'mysql -p -e x'"),
        ("psql -p5432 -U app", "psql -p5432 -U app"),
    ] {
        assert_eq!(masked_text(text), shown.replace("••", MASK), "{text}");
    }
    let test = json!(["CMD", "mysqladmin", "ping", "-ps3cret", "-P3306"]);
    assert_eq!(
        hidden(test),
        json!(["CMD", "mysqladmin", "ping", format!("-p{MASK}"), "-P3306"])
    );
    let port = json!(["psql", "-p5432"]);
    assert_eq!(hidden(port.clone()), port);
}
