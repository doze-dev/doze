//! The client command `doze connect` runs (additive to Go's protocol 2): the module's declared client
//! (`ClientCommand`) rendered for one instance, with doze's address for it (so connecting wakes it) and the password its
//! connection URL carries, and the program's place in the engine's own build once a start has resolved it.

use crate::Daemon;
use crate::view::ClientTemplate;
use doze_control::{ClientView, InstanceView};
use doze_module_proto::msg::hints::ClientCommand;
use doze_module_proto::msg::value::Value;
use std::collections::BTreeMap;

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
            .collect(),
    }
}

/// `t` for an instance reached at `endpoint` (`host:port`), the address the views say: `{host}` and `{port}` are that
/// one's, so the client dials where `doze connect` says it does. doze's own four win a name over the module's extras.
pub(crate) fn render(t: &ClientTemplate, endpoint: &str) -> ClientView {
    let (host, port) = endpoint.rsplit_once(':').unwrap_or((endpoint, ""));
    let mut vars: BTreeMap<&str, String> = t
        .extras
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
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
    let (args, env) = t.cmd.render(&vars);
    ClientView {
        program: t.cmd.program.clone(),
        path: String::new(),
        args,
        env,
        fallbacks: t.cmd.fallbacks.clone(),
    }
}

/// The password in a URL's user part (`scheme://user:pw@host`), as written; empty when there is none.
pub(crate) fn password(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority
        .rsplit_once('@')
        .and_then(|(user, _)| user.split_once(':'))
        .map(|(_, pw)| pw.to_string())
        .unwrap_or_default()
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
    }

    /// The labels are made from the config (`port = 6379`: 127.0.0.1:6379), and binding then sets the endpoint to the
    /// name's address. The client must dial that one, the address `doze connect` prints: it dialled the config's
    /// 127.0.0.1, where nothing listens with names on (valkey-cli and kcat in the market example).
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
