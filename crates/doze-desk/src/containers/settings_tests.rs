#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;
use crate::containers::fixtures::{NOW, day, evening, settings as boards};
use doze_containers_client::control::VmPhase;

fn known(e: &EngineState) -> Known {
    match cards(e) {
        Cards::Known(k) => *k,
        other => panic!("no cards: {other:?}"),
    }
}

/// The Engine page's Limits and Network cards, in the words `doze containers settings` prints.
#[test]
fn the_cards_say_every_setting_the_command_says() {
    let k = known(&day());
    // Each size with its scale: how many steps, the stop it stands at, and whether the engine decides.
    let sizes: Vec<(&str, &str, (u32, u32, bool))> = k
        .sizes
        .iter()
        .map(|s| {
            let scale = s.scale.unwrap();
            let stands = (scale.steps(), scale.stop(), scale.own);
            (s.label, s.value.as_str(), stands)
        })
        .collect();
    assert_eq!(
        sizes,
        [
            (
                "Memory",
                "up to 12 GB (sized for this machine)",
                (10, 10, true)
            ),
            ("CPUs", "all 8 cores", (5, 5, true)),
        ]
    );
    assert_eq!(k.waits, [], "nothing waits");
    let net: Vec<(&str, &str, &str)> = k
        .network
        .iter()
        .map(|r| (r.label, r.value.as_str(), r.aside.as_str()))
        .collect();
    assert_eq!(
        net,
        [
            ("Proxy", "the system's (it has none)", ""),
            ("Mirrors", "none: images come straight from Docker Hub", ""),
            (
                "Insecure",
                "none: every registry needs a certificate that checks out",
                ""
            ),
            ("Addresses", "172.17.0.0/12", "the engine's own"),
        ]
    );
    assert!(k.network.iter().all(|r| r.notes.is_empty()));
    // The page carries them, and the warm time stays its own card's.
    let page = crate::containers::engine(&day(), NOW).unwrap();
    assert_eq!(page.settings, Cards::Known(Box::new(k)));
}

/// A size kept while the VM is up waits for a sleep, and a range that overlaps the machine's is a warning.
#[test]
fn a_waiting_size_and_an_overlap_are_said() {
    let k = known(&boards::changed());
    assert_eq!(
        k.sizes.iter().map(|s| s.value.as_str()).collect::<Vec<_>>(),
        ["up to 8 GB", "4 of 8 cores"]
    );
    assert_eq!(k.waits.len(), 1);
    assert_eq!(
        k.waits.first().map(|n| n.text.clone()),
        Some(settings::waits(&Invocation::DOZE))
    );
    let pool = k.network.last().unwrap();
    assert_eq!(
        (pool.value.as_str(), pool.aside.as_str()),
        ("10.200.0.0/16", "")
    );
    let warns: Vec<&str> = pool
        .notes
        .iter()
        .filter(|n| n.warns)
        .map(|n| n.text.as_str())
        .collect();
    assert_eq!(
        warns,
        ["Overlaps utun4 (10.200.4.0/24): traffic to one of the two goes astray."]
    );
    assert_eq!(
        k.network.first().unwrap().value,
        "http://proxy.corp.example:3128, given to new containers"
    );
}

/// On a Linux host there is no VM to size: the rows say whose the memory is, and have no scale to move along.
#[test]
fn a_linux_host_has_no_sizes_to_set() {
    let k = known(&boards::linux());
    for s in &k.sizes {
        assert_eq!(s.scale, None, "{}", s.label);
    }
    assert_eq!(
        k.sizes.first().unwrap().value,
        "this machine's own (containers run on it directly)"
    );
    assert_eq!(
        k.network.len(),
        4,
        "the network's settings are every host's"
    );
}

#[test]
fn settings_not_read_show_nothing_and_an_old_engine_says_so_once() {
    assert_eq!(cards(&evening()), Cards::Unread);
    assert_eq!(
        cards(&boards::old()),
        Cards::TooOld {
            what: "This engine is older than its settings.".into(),
            fix: "doze containers install   (it replaces the engine with this release's)".into()
        }
    );
    assert_eq!(sheet(&Kept::TooOld, "Proxy"), None);
    assert_eq!(sheet(&Kept::Unread, "Proxy"), None);
}

/// When the settings are read again: the VM changed phase, the engine answers again, another version answers.
/// Anything else the engine says (a container, a sample, its footprint) reads nothing.
#[test]
fn settings_are_read_again_only_when_the_engine_itself_changed() {
    let up = day();
    assert!(!stale(&up, &up));
    let mut busier = day();
    busier.containers.pop();
    if let Some(v) = busier.known.engine.as_mut() {
        v.footprint_bytes += 1 << 20;
        v.running = 3;
    }
    assert!(!stale(&up, &busier), "a container went: not the engine");
    let mut asleep = day();
    if let Some(v) = asleep.known.engine.as_mut() {
        v.vm = VmPhase::Asleep;
    }
    assert!(
        stale(&up, &asleep),
        "a waiting size takes hold over a sleep"
    );
    assert!(stale(&asleep, &up));
    let mut lost = day();
    lost.reach = Reach::Lost;
    assert!(!stale(&up, &lost), "nothing answers: nothing to read");
    assert!(stale(&lost, &up), "it answers again");
    let mut newer = day();
    if let Some(v) = newer.known.engine.as_mut() {
        v.version = "0.2.0".into();
    }
    assert!(stale(&up, &newer), "a newer engine may have settings");
    assert!(!stale(&EngineState::default(), &EngineState::default()));
}

/// A typed setting's sheet, as the app's form: one field holding what is kept, with what may be typed under it.
#[test]
fn a_sheet_is_the_apps_form_holding_what_is_kept() {
    let kept = boards::changed().settings;
    let (about, a) = sheet(&kept, "Mirrors").unwrap();
    assert_eq!(about, "Tried in order before Docker Hub.");
    assert_eq!(
        (a.id.as_str(), a.label.as_str()),
        ("Mirrors", "Docker Hub mirrors")
    );
    let f = a.fields.first().unwrap();
    assert_eq!(
        (f.kind.as_str(), f.default.as_str(), f.help.as_str()),
        (
            kind::TEXT,
            "https://mirror.corp.example",
            settings::hint("Mirrors")
        )
    );
    let (_, proxy) = sheet(&kept, "Proxy").unwrap();
    let kinds: Vec<(&str, &str)> = proxy
        .fields
        .iter()
        .map(|f| (f.kind.as_str(), f.default.as_str()))
        .collect();
    assert_eq!(
        kinds,
        [
            (kind::CHOICE, "Manual"),
            (kind::TEXT, "http://proxy.corp.example:3128"),
            (kind::TEXT, ""),
            (kind::TEXT, "localhost .corp.example"),
            (kind::BOOL, "true"),
        ]
    );
    let form = crate::page::form::Form::new(&about, &proxy);
    assert_eq!(form.value(0), "Manual");
    assert_eq!(sheet(&kept, "Memory"), None, "a size is pressed");
}
