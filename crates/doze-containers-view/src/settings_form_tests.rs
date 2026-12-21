#![allow(clippy::unwrap_used)]
use super::*;
use crate::invocation::Invocation;
use doze_containers_proto::control::{Configure, Proxy};

fn mac() -> SettingsView {
    SettingsView {
        memory_auto_mb: 12288,
        memory_host_mb: 16384,
        cpus_host: 8,
        sized: true,
        address_pool: "172.17.0.0/12".into(),
        address_pool_default: "172.17.0.0/12".into(),
        ..SettingsView::default()
    }
}

fn values(of: &[(&str, &str)]) -> BTreeMap<String, String> {
    of.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn configure(change: Change) -> Configure {
    match change {
        Change::Configure(c) => *c,
        Change::Warm(_) => panic!("a warm time is no setting kept"),
    }
}

#[test]
fn every_row_named_here_is_a_row_the_settings_have() {
    let rows = settings::rows(&mac(), None, &Invocation::DOZE);
    for label in SIZES.iter().chain(&TYPED) {
        assert!(rows.iter().any(|r| r.label == *label), "{label}");
    }
    for label in TYPED {
        assert_eq!(sheet(label, &mac()).unwrap().label, label);
    }
    assert_eq!(sheet("Memory", &mac()), None, "a size is pressed");
}

#[test]
fn a_sizes_choices_are_the_ones_every_surface_offers_with_the_kept_one_on() {
    let said = |label: &str, v: &SettingsView| -> Vec<(String, bool)> {
        choices(label, v)
            .into_iter()
            .map(|c| (c.word, c.on))
            .collect()
    };
    let word = |w: &str, on: bool| (w.to_owned(), on);
    assert_eq!(
        said("Memory", &mac()),
        [
            word("4 GB", false),
            word("8 GB", false),
            word("12 GB", false),
            word("Auto", true)
        ]
    );
    let set = SettingsView {
        memory_mb: Some(8192),
        cpus: Some(3),
        ..mac()
    };
    assert_eq!(said("Memory", &set).get(1), Some(&word("8 GB", true)));
    // A count typed in a terminal that is none of the choices is shown among them, on.
    assert_eq!(
        said("CPUs", &set),
        [
            word("2", false),
            word("3", true),
            word("4", false),
            word("6", false),
            word("All", false)
        ]
    );
    let pressed = choices("Memory", &mac());
    assert_eq!(
        configure(pressed.first().unwrap().change.clone()).memory_mb,
        Some(4096)
    );
    assert_eq!(
        configure(pressed.last().unwrap().change.clone()).memory_mb,
        Some(0),
        "Auto gives the size back to the engine"
    );
    let linux = SettingsView {
        sized: false,
        ..mac()
    };
    assert_eq!(
        choices("Memory", &linux),
        [],
        "no VM to size on a Linux host"
    );
    assert_eq!(choices("Proxy", &mac()), [], "typed, not pressed");
}

#[test]
fn a_sheet_opens_holding_what_is_kept_and_is_read_as_typing_is() {
    let kept = SettingsView {
        mirrors: vec!["https://a.example".into(), "https://b.example".into()],
        ..mac()
    };
    let s = sheet("Mirrors", &kept).unwrap();
    let f = s.fields.first().unwrap();
    assert_eq!(
        (f.id, f.value.as_str(), f.help),
        (
            VALUE,
            "https://a.example https://b.example",
            settings::hint("Mirrors")
        )
    );
    let c = configure(filled("Mirrors", &values(&[(VALUE, " none ")]), &kept).unwrap());
    assert_eq!(c.mirrors, Some(Vec::new()));
    let c = configure(filled("Addresses", &values(&[(VALUE, "default")]), &kept).unwrap());
    assert_eq!(c.address_pool, Some(String::new()));
    assert_eq!(
        sheet("Addresses", &kept)
            .unwrap()
            .fields
            .first()
            .unwrap()
            .value,
        "default"
    );
}

#[test]
fn the_proxy_sheet_shows_what_its_mode_reads_and_changes_only_that() {
    let kept = SettingsView {
        proxy: Proxy {
            mode: ProxyMode::Manual,
            http: Some("http://proxy:3128".into()),
            https: Some("http://secure:3129".into()),
            no_proxy: vec!["localhost".into(), ".test".into()],
            containers: true,
        },
        ..mac()
    };
    let s = sheet("Proxy", &kept).unwrap();
    let held: Vec<(&str, &str)> = s.fields.iter().map(|f| (f.id, f.value.as_str())).collect();
    assert_eq!(
        held,
        [
            (MODE, "Manual"),
            (HTTP, "http://proxy:3128"),
            (HTTPS, "http://secure:3129"),
            (BYPASS, "localhost .test"),
            (CONTAINERS, "true")
        ]
    );
    let shown = |mode: &str| -> Vec<&str> {
        let v = values(&[(MODE, mode)]);
        s.fields
            .iter()
            .map(|f| f.id)
            .filter(|id| shows("Proxy", id, &v))
            .collect()
    };
    assert_eq!(shown("Manual"), [MODE, HTTP, HTTPS, BYPASS, CONTAINERS]);
    assert_eq!(shown("System"), [MODE, BYPASS, CONTAINERS]);
    assert_eq!(shown("Off"), [MODE]);
    assert!(shows("Mirrors", VALUE, &BTreeMap::new()));

    let manual = values(&[
        (MODE, "Manual"),
        (HTTP, " http://other:8080 "),
        (HTTPS, ""),
        (BYPASS, "10.0.0.0/8, .corp"),
        (CONTAINERS, "false"),
    ]);
    assert_eq!(
        configure(filled("Proxy", &manual, &kept).unwrap()).proxy,
        Some(Proxy {
            mode: ProxyMode::Manual,
            http: Some("http://other:8080".into()),
            https: None,
            no_proxy: vec!["10.0.0.0/8".into(), ".corp".into()],
            containers: false,
        })
    );
    // Off changes the mode alone: what was not shown stays as kept, for the day it is turned on again.
    let off = configure(filled("Proxy", &values(&[(MODE, "Off")]), &kept).unwrap());
    assert_eq!(
        off.proxy,
        Some(Proxy {
            mode: ProxyMode::Off,
            ..kept.proxy.clone()
        })
    );
    let system = values(&[(MODE, "System"), (BYPASS, "none"), (CONTAINERS, "true")]);
    let p = configure(filled("Proxy", &system, &kept).unwrap())
        .proxy
        .unwrap();
    assert_eq!(
        (p.mode, p.no_proxy.len(), p.containers, p.https),
        (ProxyMode::System, 0, true, kept.proxy.https.clone())
    );
}

#[test]
fn what_cannot_be_sent_names_its_field() {
    let none = values(&[(MODE, "Manual"), (HTTP, "  ")]);
    assert_eq!(
        filled("Proxy", &none, &mac()),
        Err(Wrong {
            field: HTTP,
            text: "A manual proxy needs its URL.".into()
        })
    );
    assert_eq!(
        filled("Memory", &values(&[(VALUE, "8")]), &mac()).unwrap_err(),
        Wrong {
            field: VALUE,
            text: settings::typed("Memory", "8", &mac()).unwrap_err()
        }
    );
}
