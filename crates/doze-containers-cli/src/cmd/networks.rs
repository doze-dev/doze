//! `run --network`: the networks a container is on, as Docker's CLI reads them, and whether those a person made are
//! there: the engine says that only when the container starts, which would leave one behind that cannot.

use super::Run;
use super::request::wrong;
use crate::place::Place;
use doze_containers_client::docker::{Docker, Ends};
use doze_containers_view::problem::{Problem, codes};
use doze_containers_view::{Invocation, elsewhere};
use doze_runspec::{ContainerRequest, NetworkMode};
use std::io::{self, ErrorKind, Read};

/// The network the container is made on, and those it is on besides.
pub(super) fn read(
    given: &[String],
    publishes: bool,
) -> Result<(NetworkMode, Vec<String>), Problem> {
    let Some((first, others)) = given.split_first() else {
        return Ok((NetworkMode::default(), Vec::new()));
    };
    for name in given {
        let say = |why: &str| Err(wrong(format!("--network {name}: {why}")));
        if name.contains('=') {
            return say("only a network's name is taken here, without options such as alias=");
        }
        let plain = name.strip_prefix("container:").unwrap_or(name);
        let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
        if plain.is_empty() || !plain.chars().all(ok) {
            return say("that is no network's name");
        }
    }
    let mode = NetworkMode::parse(first);
    let named = |n: &String| matches!(NetworkMode::parse(n), NetworkMode::Named(_));
    if !others.is_empty() && !given.iter().all(named) {
        return Err(wrong(
            "--network: bridge, host, none and container:NAME go alone; only networks that you made go together".into(),
        ));
    }
    let own = matches!(mode, NetworkMode::Bridge | NetworkMode::Named(_));
    if publishes && !own {
        return Err(wrong(format!(
            "-p with --network {first}: the container has no ports of its own to publish there; leave one of the two out"
        )));
    }
    let mut besides: Vec<String> = Vec::new();
    for name in others {
        if name == first || besides.contains(name) {
            return Err(wrong(format!("--network {name}: it is given twice")));
        }
        besides.push(name.clone());
    }
    Ok((mode, besides))
}

/// Refuses a request for a network that nobody made.
pub(super) fn there(
    x: &Run<'_, '_>,
    place: &Place,
    request: &ContainerRequest,
) -> Result<(), Problem> {
    let first = match &request.network_mode {
        NetworkMode::Named(name) => Some(name),
        _ => None,
    };
    let docker = Docker::at(place.docker_socket());
    for name in first.into_iter().chain(&request.extra_networks) {
        let ends = Ends {
            asked: &|| false,
            says: "stopped",
        };
        let looked = docker
            .get(&format!("/networks/{name}"), ends)
            .and_then(|body| body.take(1 << 20).read_to_end(&mut Vec::new()));
        // Any other trouble is the engine's to say when it makes the container.
        let unknown = |e: io::Error| e.kind() == ErrorKind::NotFound && e.raw_os_error().is_none();
        if looked.is_err_and(unknown) {
            return Err(missing(name, x.inv));
        }
    }
    Ok(())
}

fn missing(name: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_NO_SUCH,
        format!("there is no network {name}, so nothing was made"),
    )
    .note("networks are made with Docker's own command, once it is pointed at this engine")
    .fix(elsewhere::by_client(&format!("network create {name}"), inv))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn of(given: &[&str], publishes: bool) -> Result<(NetworkMode, Vec<String>), String> {
        let given: Vec<String> = given.iter().map(|g| (*g).to_owned()).collect();
        read(&given, publishes).map_err(|p| p.message)
    }

    #[test]
    fn a_network_is_dockers_own_or_one_that_was_made() {
        let named = |n: &str| NetworkMode::Named(n.to_owned());
        assert_eq!(of(&[], true).unwrap(), (NetworkMode::Bridge, vec![]));
        assert_eq!(of(&["shop"], true).unwrap(), (named("shop"), vec![]));
        assert_eq!(
            of(&["shop", "ops"], false).unwrap(),
            (named("shop"), vec!["ops".to_owned()])
        );
        assert_eq!(of(&["host"], false).unwrap().0, NetworkMode::Host);
        assert_eq!(of(&["none"], false).unwrap().0, NetworkMode::None);
        assert_eq!(
            of(&["container:db"], false).unwrap().0,
            NetworkMode::Container("db".to_owned())
        );
    }

    #[test]
    fn the_way_to_make_one_reaches_this_engine() {
        let p = missing("ops", &Invocation::dzc());
        let fix = "eval \"$(dzc shell-init)\"\ndocker network create ops";
        assert_eq!(p.fix.as_deref(), Some(fix));
    }

    #[test]
    fn what_cannot_be_is_said() {
        for (given, publishes, why) in [
            (&["shop", "host"][..], false, "go alone"),
            (&["shop", "shop"], false, "given twice"),
            (&["host"], true, "-p with --network host"),
            (&["container:db"], true, "no ports of its own"),
            (&["name=shop,alias=db"], false, "without options"),
            (&["../x"], false, "no network's name"),
            (&[""], false, "no network's name"),
            (&["container:"], false, "no network's name"),
        ] {
            let said = of(given, publishes).unwrap_err();
            assert!(said.contains(why), "{given:?}: {said}");
        }
    }
}
