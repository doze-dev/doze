//! The client command `doze connect` runs (additive to Go's protocol 2): the module's declared client
//! (`ClientCommand`) rendered for one instance, with doze's address for it (so connecting wakes it) and the password its
//! connection URL carries, and the program's place in the engine's own build once a start has resolved it.

use crate::Daemon;
use crate::view::ClientTemplate;
use doze_control::{ClientView, InsideView, InstanceView};
use doze_module_proto::msg::hints::ClientCommand;
use doze_module_proto::msg::value::Value;
use doze_order::Keyed;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// `cmd` for an instance whose connection URL is `url`, and whose module publishes `extras`: each text attribute is a
/// placeholder too (aws: `{region}`). Its address is left for [`render`]: it is known only once the instance is bound
/// (its name's address, or the port it really got), after the labels are made.
pub(crate) fn template(
    cmd: ClientCommand,
    url: &str,
    extras: &BTreeMap<String, Value>,
) -> ClientTemplate {
    ClientTemplate {
        cmd,
        url: url.to_owned(),
        extras: extras
            .iter()
            .filter_map(|(k, v)| match v {
                Value::String(s) => Some((k.clone(), s.clone())),
                _ => None,
            })
            .keyed(),
        inside: None,
    }
}

/// `t` for an instance reached at `endpoint` (`host:port`), the address the views say: `{host}` and `{port}` are that
/// one's, so the client dials where `doze connect` says it does. doze's own four win a name over the module's extras.
/// For a container the same is said for a client in it, which dials the container's own port there.
pub(crate) fn render(t: &ClientTemplate, endpoint: &str) -> ClientView {
    let (host, port) = endpoint.rsplit_once(':').unwrap_or((endpoint, ""));
    let (args, env) = filled(t, host, port);
    let inside = t.inside.as_ref().map(|at| {
        let (args, env) = filled(t, "127.0.0.1", &at.port.to_string());
        InsideView {
            container: at.container.clone(),
            args,
            env,
        }
    });
    ClientView {
        program: t.cmd.program.clone(),
        path: String::new(),
        args,
        env,
        fallbacks: t.cmd.fallbacks.clone(),
        inside,
    }
}

/// The arguments and variables of `t` for a client that dials `host` and `port`.
fn filled(t: &ClientTemplate, host: &str, port: &str) -> (Vec<String>, BTreeMap<String, String>) {
    let mut vars: BTreeMap<&str, String> = t
        .extras
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .keyed();
    vars.extend([
        (
            "host",
            host.trim_start_matches('[')
                .trim_end_matches(']')
                .to_string(),
        ),
        ("port", port.to_string()),
        ("url", t.url.clone()),
        ("password", password(&t.url)),
    ]);
    t.cmd.render(&vars)
}

/// The password in a URL's user part (`scheme://user:pw@host`), decoded: a client's variable takes the password
/// itself, where the URL has to escape an `@` or a `/` in it. Empty when there is none.
pub(crate) fn password(url: &str) -> String {
    authority(url)
        .rsplit_once('@')
        .and_then(|(user, _)| user.split_once(':'))
        .map(|(_, pw)| decoded(pw))
        .unwrap_or_default()
}

/// The user in a URL's user part (`scheme://user:pw@host`, `scheme://user@host`), decoded; empty when there is none.
pub(crate) fn user(url: &str) -> String {
    authority(url)
        .rsplit_once('@')
        .map(|(user, _)| user.split_once(':').map_or(user, |(u, _)| u))
        .map(decoded)
        .unwrap_or_default()
}

/// What a URL's path names (`scheme://host/shop?x=1` → `shop`), decoded; empty when it has no path.
pub(crate) fn database(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    path.split_once('/')
        .map(|(_, p)| decoded(p.trim_end_matches('/')))
        .unwrap_or_default()
}

/// The value of `name` in a URL's query (`?authSource=admin`), decoded; empty when it is not there. A name is read in
/// any case, as MongoDB's own are.
pub(crate) fn query(url: &str, name: &str) -> String {
    let before_fragment = url.split('#').next().unwrap_or_default();
    before_fragment
        .split_once('?')
        .map_or("", |(_, q)| q)
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| decoded(v))
        .unwrap_or_default()
}

/// SQL Server's other form (`sqlserver://host:1433;database=shop;user=sa;password=…`) as the usual one. A value there is
/// written as it is, or in braces.
pub(crate) fn semicolons(url: &str) -> String {
    let Some((server, rest)) = url.split_once(';') else {
        return url.to_owned();
    };
    let Some((scheme, at)) = server.split_once("://") else {
        return url.to_owned();
    };
    let value = |names: &[&str]| {
        let mut all = rest.split(';').filter_map(|p| p.split_once('='));
        let (_, v) = all.find(|(k, _)| names.iter().any(|n| n.eq_ignore_ascii_case(k.trim())))?;
        let bare = v.strip_prefix('{').and_then(|v| v.strip_suffix('}'));
        Some(encoded(bare.unwrap_or(v)))
    };
    let signed_in = value(&["user", "username", "uid"]).map_or_else(String::new, |user| {
        let password = value(&["password", "pwd"]).unwrap_or_default();
        format!("{user}:{password}@")
    });
    let database = value(&["database", "databaseName", "initial catalog"]);
    let database = database.map_or_else(String::new, |d| format!("?database={d}"));
    format!("{scheme}://{signed_in}{at}{database}")
}

/// `s` with each `%41` as the byte it stands for; a `%` that starts none is text, and so is all of `s` when the bytes
/// are not UTF-8.
fn decoded(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let mut rest = s.as_bytes();
    while let Some((first, tail)) = rest.split_first() {
        let byte = match tail {
            [hi, lo, ..] if *first == b'%' => hex_pair(*hi, *lo),
            _ => None,
        };
        out.push(byte.unwrap_or(*first));
        rest = if byte.is_some() {
            tail.get(2..).unwrap_or_default()
        } else {
            tail
        };
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

/// `s` as it is written in a URL.
fn encoded(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn hex_pair(hi: u8, lo: u8) -> Option<u8> {
    let digit = |b: u8| {
        char::from(b)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    Some(digit(hi)? * 16 + digit(lo)?)
}

/// `user:pw@host:port` of a URL.
fn authority(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}

/// Sets each client's `path` to the program in its engine's build, when a start resolved one and the program is there.
pub(crate) fn fill_paths(d: &Daemon, views: &mut [InstanceView]) {
    for v in views {
        let Some(c) = v.connect.as_mut() else {
            continue;
        };
        let Some(tc) = d.module(&v.name).and_then(|m| m.toolchain()) else {
            continue;
        };
        let dir = std::path::Path::new(&tc.bin_dir);
        let found = [c.program.clone(), format!("{}.exe", c.program)]
            .into_iter()
            .map(|p| dir.join(p))
            .find(|p| p.is_file());
        if let Some(p) = found {
            c.path = p.to_string_lossy().into_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::Labels;

    fn view(
        cmd: &ClientCommand,
        endpoint: &str,
        url: &str,
        extras: &BTreeMap<String, Value>,
    ) -> ClientView {
        render(&template(cmd.clone(), url, extras), endpoint)
    }

    fn valkey() -> ClientCommand {
        ClientCommand {
            program: "valkey-cli".into(),
            args: ["-h", "{host}", "-p", "{port}"].map(String::from).to_vec(),
            env: BTreeMap::from([("REDISCLI_AUTH".into(), "{password}".into())]),
            fallbacks: vec!["redis-cli".into()],
        }
    }

    #[test]
    fn a_client_is_rendered_for_the_instance() {
        let cmd = valkey();
        let v = view(
            &cmd,
            "127.0.0.1:6380",
            "redis://:s3cret@127.0.0.1:6380/0",
            &BTreeMap::new(),
        );
        assert_eq!(v.args, ["-h", "127.0.0.1", "-p", "6380"]);
        assert_eq!(v.env["REDISCLI_AUTH"], "s3cret");
        assert_eq!(v.fallbacks, ["redis-cli"]);
        let none = view(
            &cmd,
            "127.0.0.1:6380",
            "redis://127.0.0.1:6380",
            &BTreeMap::new(),
        );
        assert!(none.env.is_empty(), "an empty password is not set");
        let cmd = ClientCommand {
            program: "aws".into(),
            args: vec![],
            env: BTreeMap::from([("AWS_DEFAULT_REGION".into(), "{region}".into())]),
            fallbacks: vec![],
        };
        let extras = BTreeMap::from([("region".into(), Value::String("eu-west-2".into()))]);
        let v = view(&cmd, "127.0.0.1:4566", "http://127.0.0.1:4566", &extras);
        assert_eq!(v.env["AWS_DEFAULT_REGION"], "eu-west-2");
        assert_eq!(password("postgres://app:pw@h:5432/db?x=a@b"), "pw");
        assert_eq!(password("postgres://h:5432/db"), "");
        // Escaped in the URL, itself in the client's variable; what is no escape is text.
        assert_eq!(password("redis://:a%40b%2Fc@h:1/0"), "a@b/c");
        assert_eq!(password("redis://:50%@h:1/0"), "50%");
        assert_eq!(password("redis://:%zz%ff@h:1/0"), "%zz%ff");
        for (url, u, db) in [
            ("postgres://app:pw@h:5432/db?x=a@b", "app", "db"),
            ("postgres://app@h/db/", "app", "db"),
            ("redis://:pw@h:6379/0", "", "0"),
            ("redis://h:6379", "", ""),
            ("mongodb://h:27017/?tls=false", "", ""),
            ("postgres://a%40corp:pw@h/my%20db", "a@corp", "my db"),
        ] {
            assert_eq!(
                (user(url).as_str(), database(url).as_str()),
                (u, db),
                "{url}"
            );
        }
    }

    /// The labels are made from the config (`port = 6379`: 127.0.0.1:6379), and binding then sets the endpoint to the
    /// name's address. The client must dial that one, the address `doze connect` prints: it dialled the config's
    /// 127.0.0.1, where nothing listens with names on (kcat in the market example).
    #[test]
    fn the_client_dials_the_endpoint_binding_set_not_the_declared_one() {
        let kcat = ClientCommand {
            program: "kcat".into(),
            args: ["-b", "{host}:{port}", "-L"].map(String::from).to_vec(),
            env: BTreeMap::new(),
            fallbacks: vec![],
        };
        let cases: [(ClientCommand, &str, &str, &[&str]); 2] = [
            (
                valkey(),
                "127.0.0.1:6379",
                "redis://cache.market.doze:6379",
                &["-h", "198.19.29.239", "-p", "6379"],
            ),
            (
                kcat,
                "127.0.0.1:9092",
                "kafka.market.doze:9092",
                &["-b", "198.19.85.200:9092", "-L"],
            ),
        ];
        for (cmd, declared, url, want) in cases {
            let mut l = Labels {
                endpoint: declared.into(),
                connect: Some(template(cmd, url, &BTreeMap::new())),
                ..Labels::default()
            };
            // What `bound_labels` and the live front do once the instance is bound: the name's address.
            let port = declared.rsplit_once(':').unwrap().1;
            let ip = if port == "6379" {
                "198.19.29.239"
            } else {
                "198.19.85.200"
            };
            l.endpoint = format!("{ip}:{port}");
            let c = crate::view::connect(&l).unwrap();
            assert_eq!(c.args, want, "{}", c.program);
        }
        assert_eq!(crate::view::connect(&Labels::default()), None);
    }
}
