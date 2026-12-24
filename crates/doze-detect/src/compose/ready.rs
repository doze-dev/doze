//! When a Compose service is ready: its health check as the block's `ready`, or the recipe's.

use super::interpolate::Value;
use crate::expr::Expr;
use crate::recipes::Recipe;
use crate::yaml::Node;

/// The time a block has to be ready when it says nothing, in seconds.
const USUAL: u64 = 60;
/// The most that is written.
const MOST: u64 = 3600;

/// The `ready` and `ready_timeout` of a block, and what is said of them.
#[derive(Debug, Default)]
pub(super) struct Ready {
    pub(super) probe: String,
    pub(super) timeout: String,
    pub(super) remarks: Vec<String>,
}

/// A word as a shell reads it back.
fn shell(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The command a health check runs in the container's shell; `None` for a check that is turned off or empty.
fn command(check: &Node) -> Option<String> {
    if check.get("disable").is_some_and(Node::is_true) {
        return None;
    }
    let test = check.get("test")?;
    if let Some(line) = test.text() {
        return Some(line.to_owned());
    }
    let words: Vec<&str> = test.items().into_iter().filter_map(Node::text).collect();
    match words.as_slice() {
        ["CMD-SHELL", line] => Some((*line).to_owned()),
        ["CMD", args @ ..] if !args.is_empty() => {
            Some(args.iter().map(|w| shell(w)).collect::<Vec<_>>().join(" "))
        }
        _ => None,
    }
}

/// Whether a check passes too early: each of these images first starts a server that only it can reach, to set
/// itself up, and that server answers a check made over its socket.
fn too_early(check: &str, recipe: &Recipe) -> bool {
    let has = |w: &str| check.contains(w);
    match recipe.speaks {
        "postgres" => {
            let elsewhere = ["-h", "--host", "host=", "PGHOST", "://"];
            (has("pg_isready") || has("psql")) && !elsewhere.iter().any(|w| has(w))
        }
        // The clients take `localhost` for the socket.
        "mysql" => (has("mysql") || has("mariadb")) && !has("127.0.0.1") && !has("tcp"),
        // One that starts a replica set does more than ask.
        "mongodb" => has("ping") && !has("rs."),
        _ => false,
    }
}

/// A Compose duration (`1m30s`, `500ms`) in seconds, rounded up.
fn seconds(text: &str) -> Option<u64> {
    let (mut total, mut rest) = (0u64, text.trim());
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let (n, tail) = rest.split_at(digits);
        let unit = tail
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(tail.len());
        let (unit, tail) = tail.split_at(unit);
        let n: u64 = n.parse().ok()?;
        total = total.saturating_add(match unit {
            "h" => n.saturating_mul(3600),
            "m" => n.saturating_mul(60),
            "s" => n,
            "ms" => n.div_ceil(1000),
            "us" | "ns" => 1,
            _ => return None,
        });
        rest = tail;
    }
    Some(total)
}

/// How long the check lets the service take, when it says so and it is longer than a block has anyway.
fn timeout(check: &Node) -> Option<u64> {
    let read = |k: &str| check.get(k).and_then(Node::text);
    let retries = read("retries").and_then(|r| r.parse::<u64>().ok());
    let start = read("start_period").and_then(seconds);
    if retries.is_none() && start.is_none() {
        return None;
    }
    let every = read("interval").and_then(seconds).unwrap_or(30);
    let total = every
        .saturating_mul(retries.unwrap_or(3))
        .saturating_add(start.unwrap_or(0));
    (total > USUAL).then_some(total.min(MOST))
}

/// The `ready` of `service`. `usual` is the recipe and its probe for this block, when its port is the recipe's.
pub(super) fn of(
    service: &Node,
    usual: Option<(&Recipe, String)>,
    has_port: bool,
    seen: &mut dyn FnMut(&str, bool),
) -> Ready {
    let mut out = Ready::default();
    let check = service.get("healthcheck");
    let line = check.and_then(command);
    let recipe = usual.as_ref().map(|(r, _)| *r);
    let otherwise = match usual {
        Some((_, probe)) => probe,
        None if check.is_some() && has_port => "tcp()".into(),
        None => String::new(),
    };
    match line {
        Some(line) if recipe.is_none_or(|r| !too_early(&line, r)) && !line.trim().is_empty() => {
            let line = Value::read(&line).expr(&mut |t, _| Expr::from(t), seen);
            out.probe = format!("exec({})", line.hcl());
        }
        Some(line) if !line.trim().is_empty() => {
            // The check itself is not repeated: it may sign in with a password, and a remark is printed.
            out.remarks.push(
                "its health check also passes while the image sets itself up, so `ready` asks in a way that does not".into(),
            );
            out.probe = otherwise;
        }
        _ => out.probe = otherwise,
    }
    if let Some(s) = check.and_then(timeout) {
        out.timeout = format!("{s}s");
    } else if let Some(r) = recipe {
        out.timeout = r.ready_timeout.into();
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn read(check: &str, recipe: Option<&str>) -> (String, String, usize) {
        let n = crate::yaml::read(&format!("healthcheck: {check}")).unwrap();
        let usual = recipe
            .and_then(crate::recipes::recipe)
            .map(|r| (r, r.ready_for(&[])));
        let r = of(&n, usual, true, &mut |_, _| {});
        (r.probe, r.timeout, r.remarks.len())
    }

    #[test]
    fn a_health_check_is_the_probe() {
        let own = "exec(\"valkey-cli ping | grep -qE 'PONG|NOAUTH'\")";
        for (check, recipe, want, remarks) in [
            (
                "{test: [CMD, curl, -f, 'http://localhost/a b']}",
                None,
                "exec(\"curl -f 'http://localhost/a b'\")",
                0,
            ),
            (
                "{test: [CMD-SHELL, 'a || exit 1']}",
                None,
                "exec(\"a || exit 1\")",
                0,
            ),
            ("{test: [NONE]}", Some("valkey"), own, 0),
            ("{disable: true}", None, "tcp()", 0),
        ] {
            let got = read(check, recipe);
            assert_eq!((got.0.as_str(), got.2), (want, remarks), "{check}");
        }
    }

    /// A check over the network is kept; one the image's own set-up server answers is not.
    #[test]
    fn a_check_that_passes_too_early_is_replaced() {
        let tcp = "exec(\"pg_isready -h 127.0.0.1 -U postgres\")";
        for (check, recipe, want, remarks) in [
            (
                "{test: 'pg_isready -U $$POSTGRES_USER -h localhost'}",
                Some("postgres"),
                "exec(\"pg_isready -U $POSTGRES_USER -h localhost\")",
                0,
            ),
            (
                "{test: [CMD-SHELL, 'pg_isready -U app']}",
                Some("postgres"),
                tcp,
                1,
            ),
            (
                "{test: [CMD, mysqladmin, ping, -h, localhost]}",
                Some("mysql"),
                "exec(\"mysqladmin ping -h 127.0.0.1 --silent\")",
                1,
            ),
            (
                "{test: \"psql -U app -c 'select 1'\"}",
                Some("postgres"),
                tcp,
                1,
            ),
            (
                "{test: 'psql postgres://app@localhost/app -c \"select 1\"'}",
                Some("postgres"),
                "exec(\"psql postgres://app@localhost/app -c \\\"select 1\\\"\")",
                0,
            ),
            (
                "{test: [CMD, mysql, -uroot, -e, select 1]}",
                Some("mysql"),
                "exec(\"mysqladmin ping -h 127.0.0.1 --silent\")",
                1,
            ),
            (
                "{test: healthcheck.sh --connect --innodb_initialized}",
                Some("mariadb"),
                "exec(\"healthcheck.sh --connect --innodb_initialized\")",
                0,
            ),
            (
                "{test: \"mongosh --eval 'db.adminCommand(1).ping'\"}",
                Some("mongo"),
                "tcp()",
                1,
            ),
            (
                "{test: 'echo \"try {rs.status()} catch {rs.initiate()}\" | mongosh # ping'}",
                Some("mongo"),
                "exec(\"echo \\\"try {rs.status()} catch {rs.initiate()}\\\" | mongosh # ping\")",
                0,
            ),
        ] {
            let got = read(check, recipe);
            assert_eq!((got.0.as_str(), got.2), (want, remarks), "{check}");
        }
    }

    #[test]
    fn a_slow_start_keeps_its_time() {
        assert_eq!(read("{test: a, interval: 5s, retries: 5}", None).1, "");
        assert_eq!(
            read(
                "{test: a, interval: 10s, retries: 12, start_period: 1m30s}",
                None
            )
            .1,
            "210s"
        );
        assert_eq!(read("{test: a, start_period: 40s}", None).1, "130s");
        assert_eq!(
            read("{test: a, start_period: 9999999999999999999h}", None).1,
            "3600s"
        );
        assert_eq!(seconds("500ms"), Some(1));
    }
}
