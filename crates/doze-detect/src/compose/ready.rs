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

/// What a health check runs in the container.
enum Check<'n> {
    /// A line for its shell.
    Line(&'n str),
    /// A program and its arguments, each as it is.
    Program(Vec<&'n str>),
}

/// The check of `healthcheck`; `None` for one that is turned off or empty.
fn check(node: &Node) -> Option<Check<'_>> {
    if node.get("disable").is_some_and(Node::is_true) {
        return None;
    }
    let test = node.get("test")?;
    let words: Vec<&str> = test.items().into_iter().filter_map(Node::text).collect();
    let found = match (test.text(), words.as_slice()) {
        (Some(line), _) => Check::Line(line),
        (None, ["CMD-SHELL", line]) => Check::Line(line),
        (None, ["CMD", args @ ..]) if !args.is_empty() => Check::Program(args.to_vec()),
        _ => return None,
    };
    Some(found).filter(|c| !matches!(c, Check::Line(l) if l.trim().is_empty()))
}

impl Check<'_> {
    fn text(&self) -> String {
        match self {
            Check::Line(l) => (*l).to_owned(),
            Check::Program(args) => args.join(" "),
        }
    }

    /// As one line for the shell `exec(…)` has. An argument that is a variable the container is given too is read from
    /// there (`"$DB_PASSWORD"`), so that no character in its value is the shell's.
    fn expr(&self, env: &[(&str, Value)], seen: &mut dyn FnMut(&str, bool)) -> Expr {
        let mut read = |v: &Value| v.expr(&mut |t, _| Expr::from(t), seen);
        let args = match self {
            Check::Line(l) => return read(&Value::read(l)),
            Check::Program(args) => args,
        };
        let mut out = Expr::default();
        for (i, arg) in args.iter().enumerate() {
            let value = Value::read(arg);
            let name = |k: &str| k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            let own = env
                .iter()
                .find(|(k, v)| value.is_variable() && *v == value && name(k));
            out.push_text(if i > 0 { " " } else { "" });
            out.push(match own {
                Some((name, _)) => Expr::from(format!("\"${name}\"").as_str()),
                None => read(&value).shell_word(),
            });
        }
        out
    }
}

/// The words of a check, as far as they tell what it asks: parted at spaces, quotes and a shell's own signs.
fn words(check: &str) -> impl Iterator<Item = &str> + Clone {
    check
        .split(|c: char| c.is_whitespace() || "\"'`;|&()<>".contains(c))
        .filter(|w| !w.is_empty())
}

/// What the argument `flag` is given in `words` (`-h db`, `-hdb`, `--host=db`).
fn argument<'w>(words: impl Iterator<Item = &'w str> + Clone, flag: &str) -> Option<&'w str> {
    let mut words = words;
    while let Some(word) = words.next() {
        match word.strip_prefix(flag) {
            Some("") => return words.next(),
            Some(rest) if flag.len() == 2 => return Some(rest),
            Some(rest) if rest.starts_with('=') => return rest.get(1..),
            _ => {}
        }
    }
    None
}

/// Whether a check passes too early: each of these images first starts a server that only it can reach, to set
/// itself up, and that server answers a check made over its socket.
fn too_early(check: &str, recipe: &Recipe) -> bool {
    let words = words(check);
    // `/usr/bin/psql` and `psql`; never a word that only has the name in it.
    let runs = |names: &[&str]| {
        let program = |w: &str| names.contains(&w.rsplit(['/', '$']).next().unwrap_or(w));
        words.clone().any(program)
    };
    let given = |flags: &[&str]| flags.iter().find_map(|f| argument(words.clone(), f));
    match recipe.speaks {
        "postgres" => {
            // A host that starts with `/` is the folder of a socket.
            let far = |h: &str| !h.is_empty() && !h.starts_with('/');
            let in_url = |w: &str| {
                let rest = w.split_once("://").map(|(_, r)| r);
                rest.is_some_and(|r| far(r.rsplit_once('@').map_or(r, |(_, h)| h)))
            };
            let host = given(&["-h", "--host", "host", "PGHOST"]);
            runs(&["pg_isready", "psql"]) && !host.is_some_and(far) && !words.clone().any(in_url)
        }
        // The clients take `localhost` for the socket.
        "mysql" => {
            let clients = [
                "mysql",
                "mysqladmin",
                "mysqlshow",
                "mysqlcheck",
                "mariadb",
                "mariadb-admin",
                "mariadb-show",
                "mariadb-check",
            ];
            let tcp = given(&["--protocol"]).is_some_and(|p| p.eq_ignore_ascii_case("tcp"));
            let host = given(&["-h", "--host"]);
            runs(&clients) && !tcp && host != Some("127.0.0.1")
        }
        // One that starts a replica set does more than ask.
        "mongodb" => {
            let mut names = check.split(|c: char| !(c.is_alphanumeric() || c == '_'));
            let has = |n: &str| names.clone().any(|w| w == n);
            let asks = has("ping");
            asks && !names.any(|w| w == "rs")
        }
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

/// The `ready` of `service`, whose variables are `env`. `usual` is the recipe and its probe for this block.
pub(super) fn of(
    service: &Node,
    usual: Option<(&Recipe, String)>,
    has_port: bool,
    env: &[(&str, Value)],
    seen: &mut dyn FnMut(&str, bool),
) -> Ready {
    let mut out = Ready::default();
    let health = service.get("healthcheck");
    let recipe = usual.as_ref().map(|(r, _)| *r);
    let otherwise = match usual {
        Some((_, probe)) => probe,
        None if health.is_some() && has_port => "tcp()".into(),
        None => String::new(),
    };
    match health.and_then(check) {
        None => out.probe = otherwise,
        // The check itself is not repeated in a remark: it may sign in with a password, and a remark is printed.
        Some(c) if recipe.is_some_and(|r| too_early(&c.text(), r)) => {
            out.remarks.push(
                "its health check also passes while the image sets itself up, so `ready` asks in a way that does not".into(),
            );
            out.probe = otherwise;
        }
        Some(Check::Line(l)) if Value::read(l).may_be_empty() => {
            out.remarks.push(
                "its health check is all in a variable, and doze takes no empty one: write ready = exec(\"…\") with it".into(),
            );
            out.probe = otherwise;
        }
        Some(c) => out.probe = format!("exec({})", c.expr(env, seen).hcl()),
    }
    if let Some(s) = health.and_then(timeout) {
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
        let env = [("PW", Value::read("${SECRET}"))];
        let r = of(&n, usual, true, &env, &mut |_, _| {});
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
            (
                "{test: [CMD, x, -a, '${SECRET}', '${OTHER}']}",
                None,
                "exec(\"x -a \\\"$PW\\\" '${replace(env(\"OTHER\"), \"'\", \"'\\\\''\")}'\")",
                0,
            ),
            ("{test: '${CHECK}'}", None, "tcp()", 1),
            ("{test: '${CHECK:-}'}", Some("valkey"), own, 1),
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
                "exec(\"mysqladmin ping -h 127.0.0.1 -uroot --password=\\\"$MYSQL_ROOT_PASSWORD\\\" --silent\")",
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
                "exec(\"mysqladmin ping -h 127.0.0.1 -uroot --password=\\\"$MYSQL_ROOT_PASSWORD\\\" --silent\")",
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

    /// A word that only has `-h`, `tcp` or `ping` in it is no argument, and a folder is no host.
    #[test]
    fn a_check_is_read_by_whole_arguments() {
        let tcp = "exec(\"pg_isready -h 127.0.0.1 -U postgres\")";
        for (check, recipe, want, remarks) in [
            (
                "{test: [CMD, pg_isready, -d, app-history]}",
                Some("postgres"),
                tcp,
                1,
            ),
            (
                "{test: 'pg_isready -h /var/run/postgresql'}",
                Some("postgres"),
                tcp,
                1,
            ),
            ("{test: 'psql postgres:///app'}", Some("postgres"), tcp, 1),
            (
                "{test: 'mysqladmin ping -u tcp'}",
                Some("mysql"),
                "exec(\"mysqladmin ping -h 127.0.0.1 -uroot --password=\\\"$MYSQL_ROOT_PASSWORD\\\" --silent\")",
                1,
            ),
            (
                "{test: 'mongosh db-mapping'}",
                Some("mongo"),
                "exec(\"mongosh db-mapping\")",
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
