#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::too_many_lines
)]
//! A table of log lines, from the images' own sources, and the cause each reads as.
use super::*;
/// Postgres's own message (docker-library/postgres `docker-entrypoint.sh`, `docker_verify_minimum_env`), as the
/// engine keeps it: each line with its time in front.
pub(crate) const POSTGRES: [&str; 9] = [
    "2026-12-12T10:00:00.100000000Z Error: Database is uninitialized and superuser password is not specified.",
    "2026-12-12T10:00:00.100000000Z        You must specify POSTGRES_PASSWORD to a non-empty value for the",
    "2026-12-12T10:00:00.100000000Z        superuser. For example, \"-e POSTGRES_PASSWORD=password\" on \"docker run\".",
    "2026-12-12T10:00:00.100000000Z ",
    "2026-12-12T10:00:00.100000000Z        You may also use \"POSTGRES_HOST_AUTH_METHOD=trust\" to allow all",
    "2026-12-12T10:00:00.100000000Z        connections without a password. This is *not* recommended.",
    "2026-12-12T10:00:00.100000000Z ",
    "2026-12-12T10:00:00.100000000Z        See PostgreSQL documentation about \"trust\":",
    "2026-12-12T10:00:00.100000000Z        https://www.postgresql.org/docs/current/auth-trust.html",
];

/// MySQL's (docker-library/mysql 8.4 `docker-entrypoint.sh`: `mysql_error` prints the date, `[ERROR]
/// [Entrypoint]:` and its heredoc, indented by four spaces).
pub(crate) const MYSQL: [&str; 5] = [
    "2026-12-12 10:00:00+00:00 [ERROR] [Entrypoint]: Database is uninitialized and password option is not specified",
    "    You need to specify one of the following as an environment variable:",
    "    - MYSQL_ROOT_PASSWORD",
    "    - MYSQL_ALLOW_EMPTY_PASSWORD",
    "    - MYSQL_RANDOM_ROOT_PASSWORD",
];

/// MariaDB's (MariaDB/mariadb-docker `docker-entrypoint.sh`: one line after a tab).
pub(crate) const MARIADB: [&str; 2] = [
    "2026-12-12 10:00:00+00:00 [ERROR] [Entrypoint]: Database is uninitialized and password option is not specified",
    "\tYou need to specify one of MARIADB_ROOT_PASSWORD, MARIADB_ROOT_PASSWORD_HASH, MARIADB_ALLOW_EMPTY_ROOT_PASSWORD and MARIADB_RANDOM_ROOT_PASSWORD",
];

fn said(raw: &[&str]) -> Option<Read> {
    let lines: Vec<String> = raw
        .iter()
        .map(|l| crate::logs::clean(crate::logs::stamped(l, None).1))
        .collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    read(&refs).map(|f| f.read)
}

fn vars(v: &[&str]) -> Read {
    Read::Password(v.iter().map(|s| (*s).to_owned()).collect())
}

fn some(s: &str) -> Option<String> {
    Some(s.to_owned())
}

/// Every cause from the lines that show it: the images' own wording, and lines that must read as nothing.
#[test]
fn each_log_line_reads_as_its_cause() {
    let one = |l: &'static str| vec![l];
    let table: Vec<(Vec<&str>, Option<Read>)> = vec![
        (
            POSTGRES.to_vec(),
            Some(vars(&["POSTGRES_PASSWORD", "POSTGRES_HOST_AUTH_METHOD"])),
        ),
        (
            MYSQL.to_vec(),
            Some(vars(&[
                "MYSQL_ROOT_PASSWORD",
                "MYSQL_ALLOW_EMPTY_PASSWORD",
                "MYSQL_RANDOM_ROOT_PASSWORD",
            ])),
        ),
        (
            MARIADB.to_vec(),
            Some(vars(&[
                "MARIADB_ROOT_PASSWORD",
                "MARIADB_ROOT_PASSWORD_HASH",
                "MARIADB_ALLOW_EMPTY_ROOT_PASSWORD",
                "MARIADB_RANDOM_ROOT_PASSWORD",
            ])),
        ),
        // Ports: Node, Go, nginx (glibc and musl), Redis, Postgres (the port in its HINT), uvicorn, Docker's own.
        (
            one("Error: listen EADDRINUSE: address already in use :::3000"),
            Some(Read::PortInUse(Some(3000))),
        ),
        (
            one("listen tcp :8080: bind: address already in use"),
            Some(Read::PortInUse(Some(8080))),
        ),
        (
            one(
                "2026/12/12 10:00:00 [emerg] 1#1: bind() to 0.0.0.0:80 failed (98: Address already in use)",
            ),
            Some(Read::PortInUse(Some(80))),
        ),
        (
            one("2026/12/12 10:00:00 [emerg] 1#1: bind() to [::]:8080 failed (98: Address in use)"),
            Some(Read::PortInUse(Some(8080))),
        ),
        (
            one(
                "1:M 12 Dec 2026 10:00:00.123 # Warning: Could not create server TCP listening socket *:6379: bind: Address already in use",
            ),
            Some(Read::PortInUse(Some(6379))),
        ),
        (
            vec![
                "2026-12-12 10:00:00.000 UTC [1] LOG:  could not bind IPv4 address \"0.0.0.0\": Address already in use",
                "2026-12-12 10:00:00.000 UTC [1] HINT:  Is another postmaster already running on port 5432? If not, wait a few seconds and retry.",
            ],
            Some(Read::PortInUse(Some(5432))),
        ),
        (
            one(
                "ERROR:    [Errno 98] error while attempting to bind on address ('0.0.0.0', 8000): address already in use",
            ),
            Some(Read::PortInUse(Some(8000))),
        ),
        (
            one("Bind for 0.0.0.0:5432 failed: port is already allocated"),
            Some(Read::PortInUse(Some(5432))),
        ),
        (
            one("OSError: [Errno 98] Address already in use"),
            Some(Read::PortInUse(None)),
        ),
        // runc's own lines, and the shells'.
        (
            one("exec /usr/local/bin/docker-entrypoint.sh: exec format error"),
            Some(Read::WrongCpu(some("/usr/local/bin/docker-entrypoint.sh"))),
        ),
        (
            one("exec /app/server: no such file or directory"),
            Some(Read::NotFound {
                what: some("/app/server"),
                exec: true,
            }),
        ),
        (
            one("exec: \"serve\": executable file not found in $PATH"),
            Some(Read::NotFound {
                what: some("serve"),
                exec: true,
            }),
        ),
        (
            one("/bin/sh: 1: gunicorn: not found"),
            Some(Read::NotFound {
                what: some("gunicorn"),
                exec: false,
            }),
        ),
        (
            one("/docker-entrypoint.sh: line 3: yarn: command not found"),
            Some(Read::NotFound {
                what: some("yarn"),
                exec: false,
            }),
        ),
        (
            one("env: 'python3': No such file or directory"),
            Some(Read::NotFound {
                what: some("python3"),
                exec: false,
            }),
        ),
        (
            one("exec /entrypoint.sh: permission denied"),
            Some(Read::Denied {
                path: some("/entrypoint.sh"),
                exec: true,
            }),
        ),
        (
            one(
                "2026/12/12 10:00:00 [emerg] 1#1: open() \"/etc/nginx/nginx.conf\" failed (13: Permission denied)",
            ),
            Some(Read::Denied {
                path: some("/etc/nginx/nginx.conf"),
                exec: false,
            }),
        ),
        (
            one(
                "mkdir: cannot create directory '/var/lib/postgresql/data/pgdata': Permission denied",
            ),
            Some(Read::Denied {
                path: some("/var/lib/postgresql/data/pgdata"),
                exec: false,
            }),
        ),
        (
            one(
                "chmod: changing permissions of '/var/lib/postgresql/data': Operation not permitted",
            ),
            Some(Read::Denied {
                path: some("/var/lib/postgresql/data"),
                exec: false,
            }),
        ),
        (
            one("GF_PATHS_DATA='/var/lib/grafana' is not writable."),
            Some(Read::Denied {
                path: some("/var/lib/grafana"),
                exec: false,
            }),
        ),
        (
            one("touch: /data/x: Permission denied"),
            Some(Read::Denied {
                path: some("/data/x"),
                exec: false,
            }),
        ),
        // A variable said missing, in the ways programs say it.
        (
            one("Error: DATABASE_URL is not set"),
            Some(Read::Env("DATABASE_URL".into())),
        ),
        (
            one("JWT_SECRET must be set"),
            Some(Read::Env("JWT_SECRET".into())),
        ),
        (
            one("Error: environment variable PORT is required"),
            Some(Read::Env("PORT".into())),
        ),
        (
            one("Missing required environment variable: API_KEY"),
            Some(Read::Env("API_KEY".into())),
        ),
        (
            one("KeyError: 'DATABASE_URL'"),
            Some(Read::Env("DATABASE_URL".into())),
        ),
        (
            one("Please set the MEILI_MASTER_KEY"),
            Some(Read::Env("MEILI_MASTER_KEY".into())),
        ),
        (
            one("`REDIS_URL` must be specified"),
            Some(Read::Env("REDIS_URL".into())),
        ),
        // Nothing to read: no cause is made up.
        (one("Config is required"), None),
        (one("ERROR is not set"), None),
        (one("listening on :3000"), None),
        (one("2026-12-12 10:00:00 [ERROR] something broke"), None),
        (
            one("open /etc/app/config.yaml: no such file or directory"),
            None,
        ),
        (vec![], None),
    ];
    for (lines, want) in table {
        assert_eq!(said(&lines), want, "{lines:?}");
    }
}

#[test]
fn the_latest_line_a_rule_reads_wins_and_the_quote_is_the_message() {
    let raw = [
        "Error: OLD_ONE is not set",
        "starting",
        "Error: NEW_ONE is not set",
    ];
    assert_eq!(said(&raw), Some(Read::Env("NEW_ONE".into())));
    let lines: Vec<String> = POSTGRES
        .iter()
        .map(|l| crate::logs::stamped(l, None).1.to_owned())
        .collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let f = read(&refs).unwrap();
    assert_eq!(
        f.quote,
        [
            "Error: Database is uninitialized and superuser password is not specified.",
            "You must specify POSTGRES_PASSWORD to a non-empty value for the",
            "superuser. For example, \"-e POSTGRES_PASSWORD=password\" on \"docker run\".",
        ]
    );
    // A password message beats the variable it names; a port beats the line about an error after it.
    assert!(matches!(said(&MYSQL), Some(Read::Password(_))));
    let (last, errors) = last_lines(&[
        "starting",
        "",
        "panic: runtime error: index out of range",
        "goroutine 1",
    ]);
    assert_eq!(
        (last, errors),
        (
            vec![
                "starting".into(),
                "panic: runtime error: index out of range".into()
            ],
            true
        )
    );
    let (last, errors) = last_lines(&["a", "b", "c", "****"]);
    assert_eq!((last, errors), (vec!["b".into(), "c".into()], false));
}
