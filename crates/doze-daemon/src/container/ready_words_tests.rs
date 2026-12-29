#![allow(clippy::unwrap_used)]
use super::super::reset_tests::{Scratch, planner};
use super::*;

fn of(ready: &str, why: &str) -> String {
    let s = Scratch::new("words");
    let db = format!(
        "container \"db\" {{\n  image = \"mysql:8.4\"\n  port = 3306\n  env = {{ ROOT = \"r00t-word\", N = \"3\" }}\n  ready = {ready}\n}}\n"
    );
    without_command(why, &planner(&s.0, &db).want)
}

#[test]
fn a_password_in_the_command_or_in_what_it_printed_is_not_said() {
    let ready = r#"exec("mysqladmin ping -papart --password=s3cret")"#;
    let why = "not ready within 60 s: `/bin/sh -c mysqladmin ping -papart --password=s3cret` exited 1 (mysqladmin: s3cret, apart and r00t-word do not do, 3 times)";
    assert_eq!(
        of(ready, why),
        "not ready within 60 s: its `ready` command exited 1 (mysqladmin: ***, *** and *** do not do, 3 times)"
    );
}

/// The engine's own line in the log of the container; what the program says is passed on as it is.
#[test]
fn the_log_of_the_container_has_no_command_either() {
    let line = |text: &str| {
        let said = line_without_command(text.as_bytes()).into_owned();
        String::from_utf8(said).unwrap()
    };
    assert_eq!(
        line(
            "up\ndoze: not ready within 30 s: `/bin/sh -c ping --password=s3cret && [ `x` ]` exited 1 (s3cret is wrong)\nmore\n"
        ),
        "up\ndoze: not ready within 30 s: its `ready` command exited 1 (*** is wrong)\nmore\n"
    );
    for own in [
        "`/bin/sh -c a=long`\n",
        "doze: not ready within 3 s: port 1 does not listen\n",
    ] {
        assert_eq!(line(own), own);
    }
    assert_eq!(&*line_without_command(b"\xff\n"), b"\xff\n");
}

#[test]
fn a_password_in_an_address_is_hidden() {
    let ready = r#"exec("psql postgres://app:s3cret@localhost/shop?sslmode=off -c x")"#;
    let why = "not ready within 9 s: `/bin/sh -c x` exited 2 (no s3cret for app)";
    assert_eq!(
        of(ready, why),
        "not ready within 9 s: `/bin/sh -c x` exited 2 (no *** for app)"
    );
}

/// What helps is still said.
#[test]
fn why_it_did_not_pass_stays() {
    let why = "not ready within 8 s: `/bin/sh -c curl -f http://localhost` exited 127 (/bin/sh: 1: curl: not found)";
    assert_eq!(
        of(r#"exec("curl -f http://localhost")"#, why),
        "not ready within 8 s: its `ready` command exited 127 (/bin/sh: 1: curl: not found)"
    );
    let port = "not ready within 60 s: port 3306 does not listen";
    assert_eq!(of("tcp()", port), port);
}
