#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::container::tests::container;
use crate::why_read::tests::{MARIADB, MYSQL, POSTGRES};
use doze_containers_proto::{ErrorCode, Fault};
use doze_runspec::Mount;
use std::collections::BTreeMap;

fn notice(kind: &str, c: &Container, message: &str, hint: Option<&str>) -> NeedsYouView {
    let mut fault = Fault::new(ErrorCode::Host, message);
    fault.hint = hint.map(str::to_owned);
    NeedsYouView {
        fault,
        kind: kind.into(),
        subject: c.id.clone(),
        cleared: false,
        since_ms: 1,
        details: BTreeMap::new(),
    }
}

fn exited(name: &str, code: i32) -> Container {
    let mut c = container(name, ContainerPhase::Exited);
    c.exit_code = Some(code);
    c
}

/// When a container has a why: every phase and ending, with and without the engine's notices.
#[test]
fn only_a_container_that_failed_has_a_why() {
    let by = |code: i32, stopped_by: Option<&str>, oom: Option<bool>| {
        let mut c = exited("db", code);
        c.stopped_by = stopped_by.map(str::to_owned);
        c.oom = oom;
        failed(&c, &[])
    };
    for (code, stopped_by, oom, want) in [
        (1, None, None, true),
        (0, None, None, false),
        (127, None, None, true),
        (139, None, None, true),
        (137, None, None, true),
        (137, Some("docker kill"), None, false),
        (137, Some("docker stop"), Some(true), true),
        (143, None, None, false),
        (130, None, None, false),
        (1, Some("app"), None, false),
        (0, Some("docker stop"), None, false),
    ] {
        assert_eq!(
            by(code, stopped_by, oom),
            want,
            "{code} {stopped_by:?} {oom:?}"
        );
    }
    let mut c = container("api", ContainerPhase::Running);
    let keeps = notice(
        "container-keeps-exiting",
        &c,
        "api keeps exiting: exit code 1, 3 times in 40 s",
        None,
    );
    assert!(!failed(&c, &[]));
    assert!(
        failed(&c, std::slice::from_ref(&keeps)),
        "restarting between exits"
    );
    c.phase = ContainerPhase::Asleep;
    assert!(
        !failed(&c, std::slice::from_ref(&keeps)),
        "asleep is not failed"
    );
    let mut cleared = keeps.clone();
    cleared.cleared = true;
    c.phase = ContainerPhase::Running;
    assert!(!failed(&c, &[cleared]));
    let mut never = container("search", ContainerPhase::Created);
    assert!(failed(
        &never,
        &[notice(
            "port-taken",
            &never,
            "search did not start: port 7700 is taken",
            None
        )]
    ));
    never.phase = ContainerPhase::Exited;
    assert!(!failed(&never, &[]), "exited with no code");
}

fn facts<'a>(lines: &'a [String], notices: &'a [NeedsYouView]) -> Facts<'a> {
    Facts {
        lines,
        notices,
        images: &[],
        arch: "arm64",
        os: Os::Mac,
        inv: Invocation::DOZE,
    }
}

fn owned(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|l| (*l).to_owned()).collect()
}

fn fixes(w: &Why) -> Vec<(&str, &str)> {
    w.fixes
        .iter()
        .map(|f| (f.says.as_str(), f.line.as_str()))
        .collect()
}

#[test]
fn postgres_with_no_password_says_the_line_to_add_where_it_was_made() {
    let mut c = exited("db", 1);
    c.image = "postgres:17".into();
    let lines = owned(&POSTGRES);
    let w = why(&c, &facts(&lines, &[])).unwrap();
    assert_eq!(w.title, "Postgres needs a password to start");
    assert_eq!(w.short.as_deref(), Some("needs POSTGRES_PASSWORD"));
    assert_eq!(w.ended, "It exited with code 1");
    assert_eq!(w.from, "from its log");
    assert_eq!(
        fixes(&w),
        [
            (
                "Set a password in docker run: this is the image's own example, so pick your own",
                "-e POSTGRES_PASSWORD=password"
            ),
            (
                "Or, as the image offers, no password at all (it says this is not recommended)",
                "-e POSTGRES_HOST_AUTH_METHOD=trust"
            ),
        ]
    );
    assert_eq!(
        w.then.as_deref(),
        Some(
            "A container keeps what it was made with: remove this one and run it again with the change."
        )
    );
    // A Compose service: its service's environment, and `docker compose up -d` in its folder.
    let labels = &mut c.request.labels;
    labels.insert("com.docker.compose.project".into(), "blog".into());
    labels.insert("com.docker.compose.service".into(), "db".into());
    labels.insert(
        "com.docker.compose.project.working_dir".into(),
        "/Users/you/code/blog".into(),
    );
    let w = why(&c, &facts(&lines, &[])).unwrap();
    assert_eq!(
        fixes(&w)[0],
        (
            "Set a password in services › db › environment in compose.yaml: this is the image's own example, so pick your own",
            "POSTGRES_PASSWORD: password"
        )
    );
    assert_eq!(
        w.then.as_deref(),
        Some(
            "Then run docker compose up -d in /Users/you/code/blog: Compose makes it again with the change."
        )
    );
}

#[test]
fn mysql_and_mariadb_offer_the_images_other_ways_labelled() {
    let c = exited("mysql", 1);
    let lines = owned(&MYSQL);
    let w = why(&c, &facts(&lines, &[])).unwrap();
    assert_eq!(w.title, "MySQL needs a password to start");
    let lines_of: Vec<&str> = w.fixes.iter().map(|f| f.line.as_str()).collect();
    assert_eq!(
        lines_of,
        [
            "-e MYSQL_ROOT_PASSWORD=my-secret-pw",
            "-e MYSQL_ALLOW_EMPTY_PASSWORD=yes",
            "-e MYSQL_RANDOM_ROOT_PASSWORD=yes"
        ]
    );
    assert!(w.fixes[2].says.contains("GENERATED ROOT PASSWORD"));
    let lines = owned(&MARIADB);
    let w = why(&c, &facts(&lines, &[])).unwrap();
    assert_eq!(w.title, "MariaDB needs a password to start");
    assert_eq!(w.short.as_deref(), Some("needs MARIADB_ROOT_PASSWORD"));
    let lines_of: Vec<&str> = w.fixes.iter().map(|f| f.line.as_str()).collect();
    assert_eq!(
        lines_of,
        [
            "-e MARIADB_ROOT_PASSWORD=my-secret-pw",
            "-e MARIADB_ALLOW_EMPTY_ROOT_PASSWORD=yes",
            "-e MARIADB_RANDOM_ROOT_PASSWORD=yes"
        ],
        "the hash is not offered: it is a password too"
    );
}

#[test]
fn a_stack_container_is_fixed_in_its_block() {
    let mut c = exited("market-api", 1);
    crate::container::tests::stack(&mut c, "market");
    crate::container::tests::block(&mut c, "api");
    let lines = owned(&["Error: DATABASE_URL is not set"]);
    let w = why(&c, &facts(&lines, &[])).unwrap();
    assert_eq!(w.title, "market-api needs DATABASE_URL to start");
    assert_eq!(
        fixes(&w),
        [(
            "Add it, with its value, in container \"api\" in doze.hcl",
            "env = { DATABASE_URL = \"\" }"
        )]
    );
    assert_eq!(
        w.then.as_deref(),
        Some("Then run doze up: doze makes it again with the change.")
    );
}

#[test]
fn the_engines_word_comes_before_the_log() {
    // Out of memory: the engine says so; its limit doubled is the fix.
    let mut c = exited("worker", 137);
    c.oom = Some(true);
    c.request.resources.memory = 256 << 20;
    let lines = owned(&["processing batch 7", "Killed"]);
    let w = why(&c, &facts(&lines, &[])).unwrap();
    assert_eq!(
        (w.cause.clone(), w.title.as_str()),
        (Cause::OutOfMemory, "worker ran out of memory")
    );
    assert_eq!(w.short, None, "the row already says out of memory");
    assert_eq!(
        fixes(&w),
        [("Give it more, in docker run", "--memory 512m")]
    );
    assert_eq!(w.ended, "It ran out of memory and was killed (137)");
    // A published port another program holds: the engine's sentence, another port, and who holds it.
    let mut s = container("search", ContainerPhase::Created);
    s.request.ports.push(doze_runspec::PortMapping {
        host_ip: None,
        host_port: doze_runspec::HostPort::Fixed(7700),
        container_port: 7700,
        protocol: doze_runspec::Protocol::Tcp,
    });
    let mut n = notice(
        "port-taken",
        &s,
        "search did not start: port 7700 is taken by pid 812 (meilisearch)",
        None,
    );
    n.details.insert("port".into(), "7700".into());
    n.details.insert("holder_name".into(), "meilisearch".into());
    let notices = [n];
    let w = why(&s, &facts(&[], &notices)).unwrap();
    assert_eq!(w.title, "Port 7700 is already in use on this Mac");
    assert_eq!(w.short.as_deref(), Some("port 7700 is taken"));
    assert_eq!(
        w.quote,
        ["search did not start: port 7700 is taken by pid 812 (meilisearch)"]
    );
    assert_eq!(
        fixes(&w),
        [(
            "Publish it on another port of this Mac, such as 7701 (docker run)",
            "-p 7701:7700"
        )]
    );
    assert!(
        w.then
            .as_deref()
            .unwrap()
            .starts_with("Or stop meilisearch, which has it now.")
    );
}

#[test]
fn an_unknown_cause_is_its_last_lines_and_how_it_ended() {
    let c = exited("job", 2);
    let lines = owned(&[
        "2026-12-12T10:00:00Z loading",
        "2026-12-12T10:00:01Z \x1b[31mfatal: bad input\x1b[0m",
    ]);
    let w = why(&c, &facts(&lines, &[])).unwrap();
    assert_eq!(w.cause, Cause::Unknown);
    assert_eq!(w.title, "job stopped");
    assert_eq!(w.quote, ["loading", "fatal: bad input"]);
    assert_eq!(w.from, "the last error lines in its log");
    assert_eq!(
        (w.ended.as_str(), w.short.clone(), w.fixes.len()),
        ("It exited with code 2", None, 0)
    );
    let w = why(&c, &facts(&[], &[])).unwrap();
    assert_eq!((w.quote.len(), w.from), (0, "it wrote nothing to its log"));
    // Keeps exiting, with no log read: the engine's last line is read for a cause.
    let r = container("api", ContainerPhase::Running);
    let keeps = [notice(
        "container-keeps-exiting",
        &r,
        "api keeps exiting: exit code 1, 3 times in 40 s",
        Some("last line: \"DATABASE_URL is not set\""),
    )];
    let w = why(&r, &facts(&[], &keeps)).unwrap();
    assert_eq!(w.cause, Cause::Env("DATABASE_URL".into()));
    assert_eq!(w.ended, "It keeps exiting: exit code 1, 3 times in 40 s");
    assert!(
        why(
            &container("web", ContainerPhase::Running),
            &facts(&lines, &[])
        )
        .is_none()
    );
}

#[test]
fn a_mount_or_the_image_says_where_a_refusal_is_fixed() {
    let mut c = exited("db", 1);
    c.request.mounts.push(Mount::Bind {
        source: "/Users/you/pg".into(),
        target: "/var/lib/postgresql/data".into(),
        read_only: false,
        propagation: None,
    });
    let lines = owned(&[
        "chmod: changing permissions of '/var/lib/postgresql/data': Operation not permitted",
    ]);
    let w = why(&c, &facts(&lines, &[])).unwrap();
    assert_eq!(
        w.title,
        "db was not allowed to use /var/lib/postgresql/data"
    );
    assert_eq!(
        fixes(&w),
        [(
            "/var/lib/postgresql/data is /Users/you/pg on this Mac. See who owns it",
            "ls -ldn /Users/you/pg"
        )]
    );
    let lines = owned(&["exec /entrypoint.sh: permission denied"]);
    let w = why(&c, &facts(&lines, &[])).unwrap();
    assert_eq!(
        fixes(&w),
        [(
            "Make it executable where the image is built (Dockerfile)",
            "RUN chmod +x /entrypoint.sh"
        )]
    );
    let lines = owned(&["exec /usr/local/bin/app: exec format error"]);
    let w = why(&c, &facts(&lines, &[])).unwrap();
    assert_eq!(w.short.as_deref(), Some("built for another CPU"));
    assert_eq!(fixes(&w)[0].1, "docker pull --platform linux/arm64 nginx");
    let lines = owned(&["exec /app/run.sh: no such file or directory"]);
    let w = why(&c, &facts(&lines, &[])).unwrap();
    assert_eq!(w.title, "/app/run.sh was not found in db");
    assert!(w.then.as_deref().unwrap().contains("CRLF"));
}

/// An empty log, one not read yet and one that could not be read are three things, and each is said as itself.
#[test]
fn a_log_that_could_not_be_read_is_not_an_empty_one() {
    let mut c = exited("worker", 1);
    let w = why(&c, &facts(&[], &[])).unwrap();
    assert_eq!(w.from, "it wrote nothing to its log");
    assert_eq!(before_the_log(w.clone()).from, "reading its log…");
    let w = unread(w, "connection reset");
    let said = lines(&w).iter().map(crate::Line::plain).collect::<Vec<_>>();
    assert_eq!(
        said,
        [
            "✗ worker stopped",
            "  its log could not be read",
            "  Reading it failed: connection reset"
        ]
    );
    // What the engine knows is said whether or not the log can be read; the log is still not said to be there.
    c.oom = Some(true);
    let w = unread(why(&c, &facts(&[], &[])).unwrap(), "connection reset");
    assert_eq!(w.title, "worker ran out of memory");
    assert_eq!(w.from, "its log could not be read");
    // Lines that were read stay what they are.
    let read = owned(&["processing batch 7"]);
    let w = why(&c, &facts(&read, &[])).unwrap();
    assert_eq!(unread(w.clone(), "x"), w);
}
