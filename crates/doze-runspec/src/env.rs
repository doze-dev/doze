use doze_order::{Distinct, Keyed};
use std::collections::{BTreeMap, BTreeSet};

use crate::Error;

/// The `PATH` a container gets when neither the image nor the request sets one.
pub const DEFAULT_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// What the environment of a container is made from.
#[derive(Debug, Clone, Copy)]
pub struct EnvInputs<'a> {
    /// The image's `Env`.
    pub image: &'a [String],
    /// The request's additions: `NAME=value`, or a bare `NAME` to take from `client`.
    pub request: &'a [String],
    /// The environment of the client that asked (what `docker run -e NAME` reads).
    pub client: &'a BTreeMap<String, String>,
    /// The container's host name, for `HOSTNAME`.
    pub hostname: &'a str,
    /// Whether the process has a terminal, for `TERM=xterm`.
    pub tty: bool,
}

/// Builds the environment as Docker and runc do between them.
///
/// The order is Docker's: `PATH`, `HOSTNAME`, `TERM` (with a tty), each replaced in place when set, then the
/// request's variables, then the image's that the request did not name. A bare `NAME` is filled from the client's
/// environment; if the client has none, the variable is removed, the image's value and the defaults included. When
/// a name is given twice the last one wins and stays where it was written (runc's rule).
///
/// # Errors
/// A request entry with an empty name (`=value`), in Docker's wording.
pub fn merge_env(inputs: EnvInputs<'_>) -> Result<Vec<String>, Error> {
    let mut request = Vec::with_capacity(inputs.request.len());
    for entry in inputs.request {
        if key(entry).is_empty() {
            return Err(Error::invalid(format!(
                "invalid environment variable: {entry}"
            )));
        }
        match (entry.contains('='), inputs.client.get(entry.as_str())) {
            (false, Some(value)) => request.push(format!("{entry}={value}")),
            _ => request.push(entry.clone()),
        }
    }
    let named: BTreeSet<&str> = request.iter().map(|e| key(e)).distinct();
    let inherited: Vec<String> = inputs
        .image
        .iter()
        .filter(|e| !named.contains(key(e)))
        .cloned()
        .collect();
    request.extend(inherited);

    let mut defaults = vec![
        Some(format!("PATH={DEFAULT_PATH}")),
        Some(format!("HOSTNAME={}", inputs.hostname)),
    ];
    if inputs.tty {
        defaults.push(Some("TERM=xterm".to_owned()));
    }
    Ok(last_wins(replace_or_append(defaults, &request)))
}

/// Moby's `ReplaceOrAppendEnvValues`: a default is replaced where it stands, anything else is appended, and a bare
/// name removes the default of that name.
fn replace_or_append(mut defaults: Vec<Option<String>>, overrides: &[String]) -> Vec<String> {
    let slots: BTreeMap<String, usize> = defaults
        .iter()
        .enumerate()
        .filter_map(|(i, d)| d.as_deref().map(|d| (key(d).to_owned(), i)))
        .keyed();
    let mut appended = Vec::new();
    for entry in overrides {
        let slot = slots.get(key(entry)).and_then(|i| defaults.get_mut(*i));
        match (entry.contains('='), slot) {
            (true, Some(slot)) => *slot = Some(entry.clone()),
            (true, None) => appended.push(entry.clone()),
            (false, Some(slot)) => *slot = None,
            (false, None) => {}
        }
    }
    defaults.into_iter().flatten().chain(appended).collect()
}

/// runc's de-duplication: of entries with one name only the last stays, in its own place.
fn last_wins(env: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut kept: Vec<String> = env
        .into_iter()
        .rev()
        .filter(|entry| seen.insert(key(entry).to_owned()))
        .collect();
    kept.reverse();
    kept
}

/// The value of `name` in an environment, if it is set.
#[must_use]
pub fn env_value<'a>(env: &'a [String], name: &str) -> Option<&'a str> {
    env.iter()
        .rev()
        .filter_map(|entry| entry.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, value)| value)
}

/// Adds `HOME` from the resolved user if the environment has none or an empty one, as runc does just before it
/// starts the process. The new entry goes last. `home` is [`crate::ExecUser::home`]: what passwd says, even if that
/// is nothing, and `/` for a user with no entry.
#[must_use]
pub fn with_home(mut env: Vec<String>, home: &str) -> Vec<String> {
    if env_value(&env, "HOME").is_none_or(str::is_empty) {
        env.retain(|entry| key(entry) != "HOME");
        env.push(format!("HOME={home}"));
    }
    env
}

fn key(entry: &str) -> &str {
    entry.split_once('=').map_or(entry, |(k, _)| k)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(image: &[&str], request: &[&str], client: &[(&str, &str)], tty: bool) -> Vec<String> {
        let own = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let client = client
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        merge_env(EnvInputs {
            image: &own(image),
            request: &own(request),
            client: &client,
            hostname: "abc123",
            tty,
        })
        .unwrap()
    }

    #[test]
    fn defaults_come_first_and_are_replaced_in_place() {
        assert_eq!(
            run(&[], &[], &[], false),
            [format!("PATH={DEFAULT_PATH}"), "HOSTNAME=abc123".to_owned()]
        );
        assert_eq!(
            run(&["PATH=/img/bin", "A=1"], &["B=2"], &[], true),
            [
                "PATH=/img/bin",
                "HOSTNAME=abc123",
                "TERM=xterm",
                "B=2",
                "A=1"
            ]
        );
        assert_eq!(
            run(&[], &["TERM=vt100", "HOSTNAME=x"], &[], true)[1..],
            ["HOSTNAME=x", "TERM=vt100"]
        );
    }

    #[test]
    fn request_wins_and_the_last_duplicate_wins() {
        assert_eq!(run(&["A=image"], &["A=mine"], &[], false)[2..], ["A=mine"]);
        assert_eq!(
            run(&[], &["A=1", "B=2", "A=3"], &[], false)[2..],
            ["B=2", "A=3"]
        );
        assert_eq!(run(&[], &["A="], &[], false)[2..], ["A="]);
        assert_eq!(run(&[], &["A=b=c"], &[], false)[2..], ["A=b=c"]);
    }

    #[test]
    fn a_bare_name_comes_from_the_client_or_goes() {
        assert_eq!(
            run(&[], &["TOKEN"], &[("TOKEN", "s3")], false)[2..],
            ["TOKEN=s3"]
        );
        assert_eq!(run(&["TOKEN=image"], &["TOKEN"], &[], false).len(), 2);
        let no_path = run(&["PATH=/img"], &["PATH"], &[], false);
        assert_eq!(no_path, ["HOSTNAME=abc123"]);
    }

    #[test]
    fn an_empty_name_is_refused() {
        let err = merge_env(EnvInputs {
            image: &[],
            request: &["=x".to_owned()],
            client: &BTreeMap::new(),
            hostname: "h",
            tty: false,
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "invalid environment variable: =x");
    }

    #[test]
    fn home_is_added_only_when_missing() {
        assert_eq!(
            with_home(vec!["A=1".into()], "/root"),
            ["A=1", "HOME=/root"]
        );
        assert_eq!(with_home(vec!["HOME=/x".into()], "/root"), ["HOME=/x"]);
        assert_eq!(with_home(Vec::new(), ""), ["HOME="]);
        assert_eq!(
            with_home(vec!["HOME=".into(), "Z=1".into()], "/root"),
            ["Z=1", "HOME=/root"]
        );
        assert_eq!(env_value(&["A=1".into(), "A=2".into()], "A"), Some("2"));
    }
}
