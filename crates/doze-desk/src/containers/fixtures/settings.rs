//! The boards' engine settings: a 16 GB, 8-core Mac as it comes (`day`), and the day with them changed, too old
//! to have any, or on a Linux host (`doze-app shot --engine settings-changed|settings-old|settings-linux`).

use super::super::settings::Kept;
use super::super::state::EngineState;
use super::{day, read};
use serde_json::{Value, json};

fn mac() -> Value {
    json!({"memory_auto_mb": 12288, "memory_now_mb": 12288, "memory_host_mb": 16384, "cpus_host": 8,
        "cpus_now": 8, "sized": true, "address_pool": "172.17.0.0/12", "address_pool_default": "172.17.0.0/12"})
}

/// The Mac's settings with `over` laid over them.
fn kept(over: Value) -> Kept {
    let mut v = mac();
    if let (Some(v), Some(over)) = (v.as_object_mut(), over.as_object()) {
        v.extend(over.clone());
    }
    read(v).map_or(Kept::Unread, Kept::Known)
}

/// The settings of a Mac as the engine comes: it sizes itself, the system's proxy (none), no mirror.
#[must_use]
pub fn untouched() -> Kept {
    kept(json!({}))
}

/// The day with every setting changed: sizes that wait for the VM to sleep, a manual proxy given to containers, a
/// mirror, a registry over plain http, and an address range that overlaps a VPN's.
#[must_use]
pub fn changed() -> EngineState {
    let over = json!({
        "memory_mb": 8192,
        "cpus": 4,
        "restart": true,
        "proxy": {"mode": "manual", "http": "http://proxy.corp.example:3128",
            "no_proxy": ["localhost", ".corp.example"], "containers": true},
        "proxy_now": "http://proxy.corp.example:3128",
        "mirrors": ["https://mirror.corp.example"],
        "insecure": ["registry.test:5000"],
        "address_pool": "10.200.0.0/16",
        "overlaps": [{"subnet": "10.200.4.0/24", "interface": "utun4"}],
    });
    EngineState {
        settings: kept(over),
        ..day()
    }
}

/// The day on an engine from before it had settings.
#[must_use]
pub fn old() -> EngineState {
    EngineState {
        settings: Kept::TooOld,
        ..day()
    }
}

/// The day on a Linux host: containers run on the machine itself, so there is no size to set.
#[must_use]
pub fn linux() -> EngineState {
    let over = json!({"sized": false, "memory_now_mb": null, "cpus_now": null});
    EngineState {
        settings: kept(over),
        ..day()
    }
}
