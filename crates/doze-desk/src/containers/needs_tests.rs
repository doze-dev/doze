#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::attention::attention_of;
use crate::containers::fixtures::{NOW, broken};
use std::collections::BTreeMap;

#[test]
fn the_engines_notices_are_bell_items_with_the_engines_fixes() {
    let e = broken();
    let a = attention_of(items_on(&e, "arm64", Os::Mac, NOW), &BTreeMap::new());
    assert_eq!((a.red, a.yellow), (4, 1));
    let said: Vec<String> = a
        .items
        .iter()
        .map(|i| {
            let fixes: Vec<&str> = i.fixes.iter().map(|f| f.label.as_str()).collect();
            let stack = if i.stack.is_empty() {
                String::new()
            } else {
                format!(" · {}", i.stack)
            };
            format!("{}{stack} | {} | {}", i.title, i.detail, fixes.join(", "))
        })
        .collect();
    assert_eq!(
        said,
        [
            "Pulling legacy/billing:5 failed | docker.io wants a login, or has no such repository · run `docker login`, then try again | Dismiss",
            "The containers engine could not wake | at boot: the data folder is not on an APFS disk | Engine log, Try again",
            "search did not start · market | port 7700 is taken by pid 812 (meilisearch, started outside doze) | Start",
            "blog-api-1 keeps exiting | exit code 1, 3 times in 40 s · last line: \"DATABASE_URL is not set\" | Logs, Stop",
            "5.1 GB of images nothing uses | 2 images, the oldest pulled 23 days ago | See the list, Clean up",
        ]
    );
    let exiting = &a.items[3];
    assert_eq!(exiting.instance, "blog-api-1");
    let stop = &exiting.fixes[1];
    assert_eq!(
        (stop.kind, stop.verb, stop.text.as_str()),
        (FixKind::Engine, "stop", "blog-api-1")
    );
    assert_eq!(Ask::of(stop.verb), Some(Ask::Stop));
    assert_eq!(exiting.show.as_ref().unwrap().section, "logs");
    let again = &a.items[1].fixes[1];
    assert_eq!((again.verb, again.primary), ("wake-engine", true));
    assert_eq!(a.items[4].fixes[1].verb, "clean");
    assert!(!a.items[4].red);
}

#[test]
fn every_ask_has_a_word_that_reads_back() {
    for a in Ask::ALL {
        assert_eq!(Ask::of(a.word()), Some(a));
    }
    // A bare `sleep` is the engine's in the terminal (`doze containers sleep`): no ask answers to it.
    assert_eq!(Ask::of("sleep"), None);
    assert!(items(&EngineState::default(), NOW).is_empty());
}

#[test]
fn an_engine_that_hangs_again_is_told_again() {
    let first = vec![hangs(1_000)];
    let not_now = first
        .iter()
        .map(|i| (i.id.clone(), i.print.clone()))
        .collect();
    assert_eq!(attention_of(first, &not_now).hidden, 1);
    assert_eq!(attention_of(vec![hangs(90_000)], &not_now).hidden, 0);
}

/// After an update nothing is broken: an amber item, with the command as somebody with the app types it.
#[test]
fn the_machine_of_another_version_is_amber_with_dozes_own_command() {
    let mut e = EngineState::default();
    e.known.notices = serde_json::from_value(serde_json::json!([{
        "code": "host", "kind": "other-machine", "since_ms": 1,
        "message": "The virtual machine is still that of 0.1.11, and the engine is 0.1.13: what 0.1.13 repairs in it \
                    holds once it has started anew",
        "hint": "dzc sleep --force, then start your containers again",
    }]))
    .unwrap();
    let all = items_on(&e, "arm64", Os::Mac, NOW);
    let [one] = all.as_slice() else {
        panic!("{all:?}");
    };
    assert!(!one.red);
    assert_eq!(
        one.detail,
        "Its repairs hold once the engine has started anew. That stops the containers that run."
    );
    // What the button does not do is on the engine's page, whole.
    let whole = other_machine(&e);
    assert!(!whole.contains("dzc"), "{whole}");
    assert!(whole.contains("sleep --force, then doze containers start NAME for each"));
    assert_eq!(other_machine(&EngineState::default()), "");
    let [copy] = one.fixes.as_slice() else {
        panic!("{:?}", one.fixes);
    };
    assert_eq!(
        (copy.kind, copy.text.as_str()),
        (FixKind::Copy, "doze containers sleep --force")
    );
    assert_eq!(one.show.as_ref().unwrap().section, "engine");
}
