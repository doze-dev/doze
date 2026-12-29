#![allow(clippy::unwrap_used, clippy::panic)]
use std::collections::BTreeMap;

use doze_containers_client::control::Configure;
use doze_containers_client::fake::FakeEngine;
use doze_containers_view::settings_form::VALUE;
use serde_json::{Value, json};

use crate::containers::fixtures::evening;
use crate::containers::settings::{self, Cards, Kept};
use crate::hub::{EngineSource, FormOutcome, Hub, Options};

fn kept(memory_mb: Option<u32>, restart: bool) -> Value {
    json!({"memory_mb": memory_mb, "memory_auto_mb": 12288, "memory_host_mb": 16384, "cpus_host": 8,
        "restart": restart, "sized": true, "address_pool": "172.17.0.0/12",
        "address_pool_default": "172.17.0.0/12"})
}

/// A scripted engine whose VM sleeps, and a hub that has read it; `lines` are how it answers the settings' ops.
fn engine(tag: &str, lines: &[Value]) -> (FakeEngine, Hub) {
    let line = |on: &str, frames: Value| json!({"on": on, "frames": frames, "repeat": true});
    let done = json!([{"ok": {"done": {}}}]);
    let mut script = vec![
        json!({"hello": {"proto": 1, "version": "0.1.5"}}),
        line(
            "engine.status",
            json!([{"ok": {"engine": evening().engine}}]),
        ),
        line("container.list", json!([{"ok": {"containers": []}}])),
        line("image.list", json!([{"ok": {"images": []}}])),
        line("volume.list", json!([{"ok": {"volumes": []}}])),
        line(
            "disk.usage",
            json!([{"ok": {"disk": {"images_bytes": 1, "containers_bytes": 0,
            "volumes_bytes": 0, "build_cache_bytes": 0, "logs_bytes": 0, "reclaimable_bytes": 0}}}]),
        ),
        line(
            "disk.reclaim",
            json!([{"ok": {"reclaimed": {"dry_run": true, "bytes": 0, "images": []}}}]),
        ),
        line("events", done.clone()),
        line("stats", done),
    ];
    script.extend(lines.iter().cloned());
    let script: Vec<String> = script.iter().map(Value::to_string).collect();
    let run = std::env::temp_dir().join(format!("dzs-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&run);
    let fake = FakeEngine::start(&run, &script.join("\n")).unwrap();
    let mut o = Options::new(run.join("home"));
    o.engine = EngineSource::Socket(fake.socket().to_owned());
    let h = Hub::start(o);
    let start = std::time::Instant::now();
    while h.engine().engine.is_none() {
        assert!(
            start.elapsed().as_secs() < 10,
            "the hub never read the engine"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    (fake, h)
}

fn count(fake: &FakeEngine, op: &str) -> usize {
    fake.ops().iter().filter(|o| *o == op).count()
}

/// The settings are read when asked and at no other time; a change's answer is kept without a second read, and
/// neither wakes the VM.
#[test]
fn settings_are_read_when_asked_and_a_change_keeps_its_answer() {
    let (fake, h) = engine(
        "read",
        &[
            json!({"on": "engine.settings", "frames": [{"ok": {"settings": kept(None, false)}}], "repeat": true}),
            json!({"on": "engine.configure", "when": {"memory_mb": 8192},
                "frames": [{"ok": {"settings": kept(Some(8192), false)}}]}),
        ],
    );
    assert_eq!(h.engine().settings, Kept::Unread, "connecting reads none");
    assert_eq!(count(&fake, "engine.settings"), 0);
    h.engine_settings();
    let Kept::Known(v) = h.engine().settings else {
        panic!("not kept");
    };
    assert_eq!((v.memory_mb, v.memory_auto_mb), (None, 12288));
    h.engine_configure(Configure {
        memory_mb: Some(8192),
        ..Configure::default()
    })
    .unwrap();
    let Kept::Known(v) = h.engine().settings else {
        panic!("not kept");
    };
    assert_eq!(
        v.memory_mb,
        Some(8192),
        "the answer is the settings after it"
    );
    assert_eq!(count(&fake, "engine.settings"), 1, "nothing is read again");
    assert_eq!(count(&fake, "engine.wake"), 0);
    let sent: Vec<String> = fake
        .seen()
        .into_iter()
        .filter(|l| l.contains("engine.configure"))
        .collect();
    assert_eq!(sent.len(), 1);
    assert!(
        !sent.concat().contains("cpus") && !sent.concat().contains("proxy"),
        "only what changes is named: {sent:?}"
    );
}

/// An engine from before it had settings refuses the read as invalid: said once, and its cards hold no control.
#[test]
fn an_engine_too_old_for_settings_is_said_so() {
    let (_fake, h) = engine(
        "old",
        &[json!({"on": "engine.settings", "repeat": true,
            "frames": [{"err": {"code": "invalid", "message": "unknown op engine.settings"}}]})],
    );
    h.engine_settings();
    assert_eq!(h.engine().settings, Kept::TooOld);
    let Cards::TooOld { what, fix } = settings::cards(&h.engine()) else {
        panic!("cards for an engine with no settings");
    };
    assert_eq!(what, "This engine is older than its settings.");
    assert!(fix.starts_with("doze containers install"), "{fix}");
    assert_eq!(settings::sheet(&h.engine().settings, "Proxy"), None);
}

/// Another failure of the read (the engine is busy, nothing answers) leaves what was kept.
#[test]
fn a_read_that_fails_keeps_what_was_known() {
    let (_fake, h) = engine(
        "fail",
        &[
            json!({"on": "engine.settings", "frames": [{"ok": {"settings": kept(None, false)}}]}),
            json!({"on": "engine.settings", "repeat": true,
                "frames": [{"err": {"code": "internal", "message": "the store is locked"}}]}),
        ],
    );
    h.engine_settings();
    let first = h.engine().settings;
    assert!(matches!(first, Kept::Known(_)));
    h.engine_settings();
    assert_eq!(h.engine().settings, first);
}

/// A filled sheet: what cannot be read is said under its field and never reaches the engine; the engine's own
/// refusal is said under the field too, and the sheet's change is said as the command says it.
#[test]
fn a_sheet_is_checked_then_sent_and_a_refusal_is_said_under_its_field() {
    let pool = |range: &str| {
        let mut v = kept(None, false);
        v["address_pool"] = json!(range);
        v
    };
    let (fake, h) = engine(
        "sheet",
        &[
            json!({"on": "engine.settings", "frames": [{"ok": {"settings": kept(None, false)}}], "repeat": true}),
            json!({"on": "engine.configure", "when": {"address_pool": "8.8.0.0/16"},
                "frames": [{"err": {"code": "invalid", "message": "8.8.0.0/16 is not a private range"}}]}),
            json!({"on": "engine.configure", "when": {"address_pool": "10.210.0.0/16"},
                "frames": [{"ok": {"settings": pool("10.210.0.0/16")}}]}),
        ],
    );
    let values = |v: &str| BTreeMap::from([(VALUE.to_owned(), v.to_owned())]);
    assert!(
        matches!(settings::send(&h, 0, "Addresses", &values("x")), FormOutcome::Refused { field, .. } if field.is_empty()),
        "the settings are not known before they are read"
    );
    h.engine_settings();
    let wrong = settings::send(&h, h.engine().readings, "Memory", &values("8"));
    let FormOutcome::Refused { message, field } = wrong else {
        panic!("sent a size with no unit");
    };
    assert_eq!(field, VALUE);
    assert!(message.contains("is not a size of memory"), "{message}");
    let before = h.engine().readings + 1;
    assert!(
        matches!(settings::send(&h, before, "Addresses", &values("10.210.0.0/16")),
            FormOutcome::Refused { message, .. } if message == crate::containers::last_word::READ_AGAIN),
        "a sheet filled from another reading"
    );
    assert_eq!(count(&fake, "engine.configure"), 0);
    assert_eq!(
        settings::send(&h, h.engine().readings, "Addresses", &values("8.8.0.0/16")),
        FormOutcome::Refused {
            message: "8.8.0.0/16 is not a private range".into(),
            field: VALUE.into()
        }
    );
    assert_eq!(
        settings::send(
            &h,
            h.engine().readings,
            "Addresses",
            &values("10.210.0.0/16")
        ),
        FormOutcome::Done("Addresses: 10.210.0.0/16".into())
    );
}

/// A fixed state (a board, a shot) says its own settings: nothing is read, and a change has no engine to go to.
#[test]
fn a_fixed_state_says_its_own_settings() {
    let mut o = Options::new(std::env::temp_dir().join("doze-desk-no-home"));
    o.engine = EngineSource::Fixed(Box::new(crate::containers::fixtures::day()));
    let h = Hub::new(o);
    let before = h.engine().settings;
    assert!(
        matches!(before, Kept::Known(_)),
        "the board has its settings"
    );
    h.engine_settings();
    assert_eq!(h.engine().settings, before);
    assert_eq!(
        h.engine_configure(Configure::default()).unwrap_err(),
        "no containers engine is connected"
    );
}
