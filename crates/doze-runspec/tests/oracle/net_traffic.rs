//! A replayed scenario against its recording, part two: every name looked up and every connection tried.

use std::collections::BTreeSet;
use std::net::IpAddr;

use doze_runspec::net::{
    Answer, Origin, Packet, Policy, Question, Transport, Verdict, allowed, answer, policy,
};
use doze_runspec::{NetworkMode, Protocol};

use serde_json::Value;

use super::net_compare::Scene;
use super::net_replay::Box;
use super::{Report, strings, text};

/// A lookup, reduced to what can be compared: answered here with these, answered here with nothing, failed
/// here, or left to another server.
fn class_of_recording(
    lookup: &Value,
    known: &BTreeSet<String>,
    names: &BTreeSet<String>,
) -> String {
    let answers = strings(&lookup["answers"]);
    let local = answers
        .iter()
        .any(|a| known.contains(a) || names.contains(a));
    match (local, text(&lookup["status"])) {
        (true, _) => format!("here: {}", answers.join(" ")),
        (false, "SERVFAIL") => "failed here".to_owned(),
        (false, "NOERROR") if answers.is_empty() => "nothing, or elsewhere".to_owned(),
        _ => "elsewhere".to_owned(),
    }
}

fn class_of_answer(reply: &Answer, recorded: &str) -> String {
    let open = recorded == "nothing, or elsewhere";
    match reply {
        Answer::Addresses(list) => {
            let sorted: BTreeSet<String> = list.iter().map(ToString::to_string).collect();
            format!("here: {}", sorted.into_iter().collect::<Vec<_>>().join(" "))
        }
        Answer::Names(list) => format!("here: {}", list.join(" ")),
        Answer::ServFail => "failed here".to_owned(),
        // Nothing found here and an empty answer from the next server look the same from inside the container.
        Answer::NoData | Answer::Forward if open => recorded.to_owned(),
        Answer::NoData => "nothing".to_owned(),
        Answer::NxDomain => "no such name".to_owned(),
        Answer::Forward => "elsewhere".to_owned(),
    }
}

pub(crate) fn lookups(scene: &Scene<'_>, name: &str, made: &Box, report: &mut Report) -> usize {
    let probe = &scene.case["probes"][name];
    let plan = scene.plan(scene.owner(made));
    let known = scene.known_addresses();
    let names: BTreeSet<String> = scene
        .world
        .state
        .endpoints
        .iter()
        .map(|e| format!("{}.{}", e.container_name, e.network))
        .collect();
    let listed = plan
        .resolv_conf
        .as_deref()
        .unwrap_or("")
        .lines()
        .find_map(|l| l.strip_prefix("search "));
    let own_domain = scene
        .owner(made)
        .hostname
        .split_once('.')
        .map(|(_, domain)| domain.to_owned());
    let search = listed
        .and_then(|l| l.split_whitespace().next())
        .map(str::to_owned)
        .or(own_domain);
    let mut count = 0;
    for (key, lookup) in probe["lookups"].as_object().unwrap() {
        let (kind, asked) = key.split_once(':').unwrap();
        // busybox nslookup puts the first search domain after a name that has no dot, and without a search list
        // takes the domain of the container's own host name for one. That is the client's doing, so it is done
        // here to the question and not in the model.
        let sent = match &search {
            Some(domain) if !asked.contains('.') => format!("{asked}.{domain}"),
            _ => asked.to_owned(),
        };
        let question = match kind.split('#').next().unwrap() {
            "a" => Question::A(sent),
            "aaaa" => Question::Aaaa(sent),
            _ => Question::Ptr(asked.parse().unwrap()),
        };
        let recorded = class_of_recording(lookup, &known, &names);
        let embedded = text(&lookup["server"]) == "127.0.0.11";
        let ours = match &plan.dns {
            Some(view) => class_of_answer(&answer(view, &question, 0), &recorded),
            // With no embedded server the question goes straight to the resolvers in resolv.conf.
            None => class_of_answer(&Answer::Forward, &recorded),
        };
        report.same(
            &format!("{name}.server[{key}]"),
            &embedded,
            &plan.dns.is_some(),
        );
        report.same(
            &format!("{name}.lookup[{key}]"),
            recorded.as_str(),
            ours.as_str(),
        );
        count += 1;
    }
    count
}

fn expect(verdict: Verdict, tcp: bool) -> bool {
    match verdict {
        Verdict::Drop => false,
        // Every container in a scenario serves TCP 8080 and nothing else.
        Verdict::ToContainer(_, port) => !tcp || port == 8080,
        // Nothing listens on the engine host at the ports these scenarios try.
        Verdict::ToHost => !tcp,
        // Beyond this engine's host nothing knows the way back to a container's own address.
        Verdict::ToOutside { masquerade } => masquerade,
    }
}

fn target(scene: &Scene<'_>, label: &str, made: &Box) -> Option<(IpAddr, u16)> {
    let parts: Vec<&str> = label.split('/').collect();
    let address_of = |container: &str, network: &str, v6: bool| {
        let id = &scene.world.boxes.get(container)?.id;
        let endpoint = scene
            .world
            .state
            .endpoints
            .iter()
            .find(|e| e.container == *id && e.network == network)?;
        if v6 { endpoint.ipv6 } else { endpoint.ipv4 }
    };
    let host_port = |road: &str| {
        let container = road.split(':').next()?;
        text(&scene.case["containers"][container]["Ports"]["8080/tcp"][0]["HostPort"])
            .parse()
            .ok()
    };
    let host: IpAddr = text(&scene.engine["host_address"]).parse().ok()?;
    match parts.as_slice() {
        ["engine-host"] => Some((host, 0)),
        ["outside"] => Some(("1.1.1.1".parse().ok()?, 53)),
        ["gateway", network] => Some((
            scene.world.state.network(network)?.ipv4.as_ref()?.gateway,
            0,
        )),
        ["published-via-engine-host", road, _] => Some((host, host_port(road)?)),
        ["published-on-loopback", road] => Some(("127.0.0.1".parse().ok()?, host_port(road)?)),
        ["published-via-own-gateway", network, road, _] => {
            let _ = made;
            Some((
                scene.world.state.network(network)?.ipv4.as_ref()?.gateway,
                host_port(road)?,
            ))
        }
        [container, network, family] => {
            Some((address_of(container, network, *family == "v6")?, 8080))
        }
        _ => None,
    }
}

/// Every connection the recording tried, against the reference decision.
pub(crate) fn reach(
    scene: &Scene<'_>,
    name: &str,
    made: Option<&Box>,
    rules: &Policy,
    report: &mut Report,
) -> usize {
    let recorded = match made {
        Some(_) => &scene.case["probes"][name]["reach"],
        None => &scene.case["from_engine_host"],
    };
    let owner = made.map(|m| scene.owner(m));
    let mut count = 0;
    for (label, outcome) in recorded.as_object().into_iter().flatten() {
        let Some((to, port)) = owner.map_or_else(
            || target(scene, label, &Box::default()),
            |m| target(scene, label, m),
        ) else {
            report.same(&format!("{name}.reach[{label}]"), "a target", "unknown");
            continue;
        };
        let from = match owner {
            None => Some(Origin::Host),
            Some(m) if m.mode == NetworkMode::Host => Some(Origin::Host),
            Some(m) => scene.world.source_for(&m.id, to).map(Origin::Container),
        };
        for (kind, seen) in outcome.as_object().unwrap() {
            let tcp = kind == "tcp";
            let transport = if tcp {
                Transport::Port(Protocol::Tcp, port)
            } else {
                Transport::Icmp
            };
            // A container with no address at all sends nothing.
            let ours = from.is_some_and(|from| {
                expect(
                    allowed(
                        rules,
                        &Packet {
                            from,
                            to,
                            transport,
                        },
                    ),
                    tcp,
                )
            });
            report.same(
                &format!("{name}.reach[{label}].{kind}"),
                &seen.as_bool().unwrap(),
                &ours,
            );
            count += 1;
        }
    }
    count
}

pub(crate) fn rules(scene: &Scene<'_>) -> Policy {
    let host: IpAddr = text(&scene.engine["host_address"]).parse().unwrap();
    policy(&scene.world.state, &[host])
}
