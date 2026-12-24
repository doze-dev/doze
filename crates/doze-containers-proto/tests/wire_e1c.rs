//! What track E1c added to both protocols, all additive (the numbers stay 1 and 2): `engine.warm`, `timestamps` on
//! `container.logs`, a wake's `client`, a pull layer's `reference`, an image's `origin`, and
//! network bytes in a `stats` sample (control) and in the guest's `stats`. A line an older peer writes still reads,
//! and a value without the new fields writes the bytes it wrote before.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_containers_proto::control::{
    ContainerStatsView, Event, EventKind, ImageView, Op, PullProgress, Request, WakeView,
};
use doze_containers_proto::guest::ContainerStats;
use doze_containers_proto::wire::{decode, encode};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

/// Reads `old` and writes it back unchanged.
fn same<T: serde::Serialize + serde::de::DeserializeOwned>(old: &str) -> T {
    let value: T = decode(old.as_bytes()).unwrap();
    assert_eq!(line(&value), old);
    value
}

fn digest() -> String {
    format!("sha256:{}", "cd".repeat(32))
}

#[test]
fn a_wake_names_the_client_that_asked() {
    let old = r#"{"cause":"control: engine.wake","took_ms":431,"at_ms":9}"#;
    let w: WakeView = same(old);
    assert_eq!(w.client, None);
    let w: WakeView =
        same(r#"{"cause":"control: engine.wake","took_ms":431,"at_ms":9,"client":"top"}"#);
    assert_eq!(w.client.as_deref(), Some("top"));
    let old = r#"{"seq":4,"at_ms":9,"event":"wake","cause":"control: engine.wake","took_ms":431}"#;
    let e: Event = same(old);
    assert!(matches!(e.kind, EventKind::Wake { client: None, .. }));
    let new = r#"{"seq":4,"at_ms":9,"event":"wake","cause":"start","took_ms":80,"container":"a","client":"app"}"#;
    let e: Event = same(new);
    assert!(matches!(e.kind, EventKind::Wake { client: Some(c), .. } if c == "app"));
}

#[test]
fn a_pull_layer_names_its_image_on_events() {
    let d = digest();
    let old = format!(r#"{{"step":"layer","digest":"{d}","state":"done","done_bytes":7}}"#);
    let p: PullProgress = same(&old);
    assert!(matches!(
        p,
        PullProgress::Layer {
            reference: None,
            ..
        }
    ));
    let new = format!(
        r#"{{"step":"layer","digest":"{d}","state":"done","done_bytes":7,"reference":"redis:8"}}"#
    );
    let p: PullProgress = same(&new);
    assert!(matches!(p, PullProgress::Layer { reference: Some(r), .. } if r == "redis:8"));
}

#[test]
fn an_image_says_how_it_came_when_not_by_a_pull() {
    let old = format!(
        r#"{{"digest":"{}","references":["x:1"],"platform":{{"os":"linux","architecture":"arm64"}},"unique_bytes":1,"shared_bytes":0,"pulled_ms":5}}"#,
        digest()
    );
    let i: ImageView = same(&old);
    assert_eq!(i.origin, None);
    let new = old.replace(r#""pulled_ms":5}"#, r#""pulled_ms":5,"origin":"loaded"}"#);
    let i: ImageView = same(&new);
    assert_eq!(i.origin.as_deref(), Some("loaded"));
}

#[test]
fn a_stats_sample_carries_network_bytes_when_counted() {
    let old = r#"{"id":"a","memory_bytes":1,"cpu_usec":2,"pids":3}"#;
    let s: ContainerStatsView = same(old);
    assert_eq!((s.net_rx_bytes, s.net_tx_bytes), (None, None));
    let new =
        r#"{"id":"a","memory_bytes":1,"cpu_usec":2,"pids":3,"net_rx_bytes":0,"net_tx_bytes":1500}"#;
    let s: ContainerStatsView = same(new);
    assert_eq!((s.net_rx_bytes, s.net_tx_bytes), (Some(0), Some(1500)));
    let old = r#"{"container":"a","memory_bytes":1,"cpu_usec":2,"pids":3}"#;
    let g: ContainerStats = same(old);
    assert_eq!((g.rx_bytes, g.tx_bytes), (None, None));
    let new =
        r#"{"container":"a","memory_bytes":1,"cpu_usec":2,"pids":3,"rx_bytes":10,"tx_bytes":20}"#;
    let g: ContainerStats = same(new);
    assert_eq!((g.rx_bytes, g.tx_bytes), (Some(10), Some(20)));
}

#[test]
fn a_guests_stats_carry_disk_bytes_when_counted() {
    let old = r#"{"container":"a","memory_bytes":1,"cpu_usec":2,"pids":3}"#;
    let g: ContainerStats = same(old);
    assert_eq!((g.read_bytes, g.written_bytes), (None, None), "not known");
    let new = r#"{"container":"a","memory_bytes":1,"cpu_usec":2,"pids":3,"read_bytes":0,"written_bytes":4096}"#;
    let g: ContainerStats = same(new);
    assert_eq!((g.read_bytes, g.written_bytes), (Some(0), Some(4096)));
}

#[test]
fn a_start_says_how_the_container_is_asked_to_end() {
    use doze_containers_proto::guest::{Op as GuestOp, StopRule};
    let rule = |op| match op {
        GuestOp::Start {
            stop_signal: signal,
            stop_secs: grace_secs,
            ..
        } => StopRule { signal, grace_secs },
        op => panic!("{op:?}"),
    };
    let old: GuestOp = decode(br#"{"op":"start","container":"a","stdio":"t"}"#).unwrap();
    assert_eq!(rule(old), StopRule::default());
    let new = r#"{"op":"start","container":"a","stop_signal":2,"stop_secs":60,"stdio":"t"}"#;
    let own = StopRule {
        signal: 2,
        grace_secs: 60,
    };
    assert_eq!(rule(same(new)), own);
}

#[test]
fn logs_ask_for_timestamps_only_when_wanted() {
    let old = r#"{"id":3,"op":"container.logs","container":"web","follow":true}"#;
    let r: Request = decode(old.as_bytes()).unwrap();
    assert!(matches!(
        r.op,
        Op::ContainerLogs {
            timestamps: false,
            ..
        }
    ));
    let new = r#"{"id":3,"op":"container.logs","container":"web","follow":true,"timestamps":true}"#;
    let r: Request = same(new);
    assert!(matches!(
        r.op,
        Op::ContainerLogs {
            timestamps: true,
            ..
        }
    ));
}

#[test]
fn the_warm_window_is_set_in_seconds_or_for_ever() {
    let r: Request = same(r#"{"id":5,"op":"engine.warm","secs":1800}"#);
    assert_eq!(r.op, Op::EngineWarm { secs: Some(1800) });
    let r: Request = same(r#"{"id":6,"op":"engine.warm","secs":0}"#);
    assert_eq!(r.op, Op::EngineWarm { secs: Some(0) });
    let r: Request = same(r#"{"id":7,"op":"engine.warm"}"#);
    assert_eq!(r.op, Op::EngineWarm { secs: None });
}

#[test]
fn a_change_of_settings_names_only_what_changes() {
    use doze_containers_proto::control::{Answer, Configure, Proxy, ProxyMode, SettingsView};
    let r: Request = same(r#"{"id":8,"op":"engine.settings"}"#);
    assert_eq!(r.op, Op::EngineSettings);
    let r: Request = same(r#"{"id":9,"op":"engine.configure","memory_mb":8192}"#);
    let want = Configure {
        memory_mb: Some(8192),
        ..Configure::default()
    };
    assert_eq!(r.op, Op::EngineConfigure(Box::new(want)));
    let r: Request = same(
        r#"{"id":10,"op":"engine.configure","proxy":{"mode":"manual","http":"http://p:3128","no_proxy":[".corp"]},"mirrors":[]}"#,
    );
    let Op::EngineConfigure(c) = r.op else {
        panic!("not a configure")
    };
    let proxy = c.proxy.unwrap();
    assert_eq!(
        (proxy.mode, proxy.no_proxy),
        (ProxyMode::Manual, vec![".corp".to_owned()])
    );
    assert_eq!((c.mirrors, c.insecure, c.cpus), (Some(vec![]), None, None));
    assert_eq!(Proxy::default().mode, ProxyMode::System);
    // The least an engine says.
    let least = r#"{"settings":{"memory_auto_mb":12288,"memory_host_mb":16384,"cpus_host":8,"address_pool":"172.17.0.0/12","address_pool_default":"172.17.0.0/12"}}"#;
    let a: Answer = serde_json::from_str(least).unwrap();
    let Answer::Settings(v) = a else {
        panic!("not settings")
    };
    assert_eq!(
        (v.memory_mb, v.restart, v.proxy.mode),
        (None, false, ProxyMode::System)
    );
    assert_eq!(SettingsView::default().mirrors, Vec::<String>::new());
}
