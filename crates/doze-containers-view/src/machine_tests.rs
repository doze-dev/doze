#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use doze_containers_proto::control::WakeView;
use serde_json::json;

const NOW: u64 = 1_796_374_800_000;
const MIN: u64 = 60_000;

fn engine(vm: &str) -> EngineView {
    serde_json::from_value(json!({"vm": vm, "running": 0, "version": "0.1.2"})).unwrap()
}

fn seen(waking_for_ms: Option<u64>) -> Seen {
    Seen {
        now_ms: NOW,
        waking_for_ms,
        os: Os::Mac,
    }
}

fn said(v: &EngineView) -> String {
    line(v, &seen(None)).text
}

/// Storyboard app-01, app-02, app-04: Home's Machine line.
#[test]
fn the_machine_line_says_what_the_engine_costs_now() {
    let mut v = engine("awake");
    v.running = 4;
    v.since_ms = Some(NOW - 41 * MIN);
    v.footprint_bytes = 1_181_116_006;
    // An engine with no window never sleeps by itself, and is not said to.
    assert_eq!(said(&v), "awake 41m · 1.1 GB · kept warm");
    v.warm_secs = Some(1800);
    assert_eq!(said(&v), "awake 41m · 1.1 GB · sleeps when idle");
    assert_eq!(line(&v, &seen(None)).mark.glyph, "●");
    let mut day_one = engine("asleep");
    day_one.daemon_bytes = Some(8_283_750);
    assert_eq!(said(&day_one), "asleep · 7.9 MB");
    let mut evening = day_one.clone();
    evening.since_ms = Some(NOW - 300 * MIN);
    evening.wakes_in_ms = Some(431);
    assert_eq!(said(&evening), "asleep 5h · 7.9 MB · wakes in about 0.4 s");
    assert_eq!(pill(&evening, NOW).text, "asleep 5h");
    assert_eq!(pill(&v, NOW).text, "awake 41m");
    assert_eq!(menu_line(&v), "Engine awake · 1.1 GB");
    assert_eq!(menu_line(&evening), "Engine asleep · 7.9 MB");
    assert_eq!(menu_line(&engine("waking")), "Engine waking");
    assert_eq!(menu_line(&engine("failed")), "Engine could not wake");
}

/// Storyboard moves-03 and moves-08: a wake's steps, its time, its failure.
#[test]
fn a_wake_says_its_step_then_its_time_and_words_only_past_a_second() {
    let mut v = engine("waking");
    v.wakes_in_ms = Some(431);
    for step in ["boot", "agent", "mounts"] {
        v.step = Some(step.into());
        assert_eq!(line(&v, &seen(Some(330))).text, format!("waking · {step}"));
    }
    assert_eq!(
        line(&v, &seen(Some(1000))).text,
        "waking, usually 0.4 s on this Mac"
    );
    v.wakes_in_ms = None;
    assert_eq!(line(&v, &seen(Some(5000))).text, "waking · mounts");
    let mut up = engine("awake");
    up.running = 1;
    up.last_wake = Some(WakeView {
        cause: "control: engine.wake".into(),
        took_ms: 431,
        stages: Vec::new(),
        at_ms: NOW - 2000,
        client: None,
    });
    assert_eq!(said(&up), "awake · woke in 431 ms");
    let mut failed = engine("failed");
    failed.step = Some("boot".into());
    assert_eq!(said(&failed), "could not wake · at boot");
    assert_eq!(line(&failed, &seen(None)).mark.glyph, "✗");
    assert_eq!(pill(&failed, NOW).text, "could not wake");
}

/// Storyboard moves-06 and moves-07: the warm window's clock, and a stop.
#[test]
fn an_empty_engine_counts_down_to_its_sleep_and_a_stop_names_how_many() {
    let mut v = engine("awake");
    v.sleeps_at_ms = Some(NOW + 30 * MIN);
    assert_eq!(said(&v), "awake · empty · sleeps in 30:00");
    v.sleeps_at_ms = Some(NOW + 1000);
    assert_eq!(said(&v), "awake · empty · sleeps in 0:01");
    v.sleeps_at_ms = None;
    assert_eq!(said(&v), "awake · empty");
    let mut stopping = engine("stopping");
    assert_eq!(said(&stopping), "stopping");
    stopping.running = 4;
    assert_eq!(said(&stopping), "stopping · 4 containers");
}

/// Storyboard app-09.
#[test]
fn the_engine_pages_cards_say_only_what_the_engine_measured() {
    let mut v = engine("awake");
    v.running = 4;
    v.footprint_bytes = 1_181_116_006;
    v.warm_bytes = Some(140 << 20);
    v.daemon_bytes = Some(8_283_750);
    let m = memory(&v);
    assert_eq!(
        (m.now.as_str(), m.while_what.as_str()),
        ("1.1 GB", "while 4 containers run")
    );
    assert_eq!(
        (m.warm.as_deref(), m.asleep.as_deref()),
        (Some("140 MB"), Some("7.9 MB"))
    );
    let w = warm(&v, WarmControl::default());
    // An engine that names no window never sleeps by itself.
    assert_eq!(
        (w.window.as_deref(), w.cost.as_deref(), w.choices.len()),
        (Some("Always"), Some(WARM_NEVER), 0)
    );
    assert_eq!(
        w.sentence,
        "After the last container stops, the engine stays warm so the next one starts at once."
    );
    v.warm_secs = Some(1800);
    v.wakes_in_ms = Some(431);
    let w = warm(&v, WarmControl::Settable);
    assert!(
        w.sentence
            .ends_with("starts at once instead of waiting 0.4 s for a wake.")
    );
    assert_eq!(w.window.as_deref(), Some("30 min"));
    assert_eq!(
        w.cost.as_deref(),
        Some(format!("30 min costs 140 MB for up to 30 min. {WARM_SOONER}").as_str())
    );
    assert_eq!(
        w.choices,
        [
            ("Off", false),
            ("5 min", false),
            ("30 min", true),
            ("1 hour", false),
            ("Always", false)
        ]
    );
    v.warm_secs = Some(3600);
    assert_eq!(
        warm(&v, WarmControl::ReadOnly).window.as_deref(),
        Some("1 hour")
    );
    v.warm_secs = Some(0);
    let off = warm(&v, WarmControl::ReadOnly);
    assert_eq!((off.window.as_deref(), off.cost), (Some("Off"), None));
    let asleep = memory(&engine("asleep"));
    assert_eq!(
        (asleep.now.as_str(), asleep.while_what.as_str()),
        ("-", "asleep")
    );
}

#[test]
fn the_disk_card_has_three_parts_that_share_the_bar() {
    let d = DiskView {
        images_bytes: 98 << 20,
        volumes_bytes: 26 << 20,
        containers_bytes: 10 << 20,
        build_cache_bytes: 5 << 20,
        logs_bytes: 2 << 20,
        reclaimable_bytes: 0,
    };
    let parts = disk(&d);
    let names: Vec<(&str, &str)> = parts.iter().map(|p| (p.name, p.size.as_str())).collect();
    assert_eq!(
        names,
        [
            ("Images", "98 MB"),
            ("Volumes", "26 MB"),
            ("Everything else", "17 MB")
        ]
    );
    assert!((parts.iter().map(|p| p.share).sum::<f64>() - 1.0).abs() < 1e-9);
    assert!(disk(&DiskView::default()).iter().all(|p| p.share == 0.0));
}

/// Board moves-06's last frame: an early sleep says why, in place of the figures.
#[test]
fn an_engine_that_slept_early_says_why() {
    let mut v = engine("asleep");
    v.daemon_bytes = Some(8_283_750);
    v.since_ms = Some(NOW - 2 * MIN);
    v.slept_because = Some("memory was short".into());
    assert_eq!(said(&v), "asleep 2m · the Mac was short of memory");
    v.slept_because = Some("asked by app".into());
    assert_eq!(said(&v), "asleep 2m · put to sleep by the app");
    v.slept_because = None;
    assert_eq!(said(&v), "asleep 2m · 7.9 MB");
}

#[test]
fn a_typed_window_is_minutes_hours_seconds_off_or_always() {
    assert_eq!(warm_typed("5m"), Some(Some(300)));
    assert_eq!(warm_typed("1h"), Some(Some(3600)));
    assert_eq!(warm_typed("90s"), Some(Some(90)));
    assert_eq!(warm_typed("off"), Some(Some(0)));
    assert_eq!(warm_typed("always"), Some(None));
    for wrong in [
        "",
        "5",
        "m",
        "-5m",
        "+5m",
        "5d",
        "five",
        "99999999999999999h",
    ] {
        assert_eq!(warm_typed(wrong), None, "{wrong}");
    }
}

#[test]
fn the_choices_step_and_mark_the_one_in_force() {
    assert_eq!(warm_step(Some(1800), true), Some(Some(3600)));
    assert_eq!(warm_step(Some(1800), false), Some(Some(300)));
    assert_eq!(warm_step(Some(3600), true), Some(None));
    assert_eq!(warm_step(None, false), Some(Some(3600)));
    assert_eq!(
        (warm_step(None, true), warm_step(Some(0), false)),
        (None, None)
    );
    // One of the person's own goes to the choice beside it.
    assert_eq!(warm_step(Some(600), true), Some(Some(1800)));
    assert_eq!(warm_step(Some(600), false), Some(Some(300)));
    let rows = warm_rows(Some(1800));
    assert_eq!(rows[0].plain(), " off   5 min  [30 min]  1 hour   always ");
    assert_eq!(rows[2].plain(), WARM_SOONER);
    assert_eq!(warm_rows(None)[1].plain(), WARM_NEVER);
    assert!(warm_rows(Some(600))[0].plain().ends_with("[10 min]"));
    // 80 columns: nothing wraps behind the engine screen's labels.
    assert!(rows.iter().all(|r| r.plain().len() <= 68));
}

#[test]
fn an_engine_kept_warm_is_not_said_to_sleep() {
    assert_eq!(idle_word(Some(1800)), "sleeps when idle");
    assert_eq!(idle_word(None), "kept warm");
}
