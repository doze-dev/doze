//! Which volumes the new container would not have.
#![allow(clippy::unwrap_used)]

use super::kept_tests::{Stack, container, data, id, mount, unnamed};
use super::unseen::of;
use doze_config::Unseen;
use doze_containers_proto::control::{ContainerView, VolumeView};
use doze_runspec::Mount;
use serde_json::json;

const AT: &str = "/var/lib/db";

fn lost(tag: &str, mounts: &[Mount], block: &str) -> Vec<Unseen> {
    let me = id("01d0");
    let old: ContainerView =
        serde_json::from_value(container(&me, json!({ "mounts": mounts }))).unwrap();
    let named = json!({"name": "shop-db-data", "bytes": 1, "used_by": [me], "anonymous": false});
    let all: Vec<VolumeView> =
        serde_json::from_value(json!([unnamed(&data(), &me), named])).unwrap();
    let (want, _) = Stack::new(tag).want(block);
    of(&old, &all, &want)
}

fn unseen(volume: &str, name: &str, path: &str) -> Unseen {
    Unseen {
        volume: volume.into(),
        name: name.into(),
        path: path.into(),
    }
}

/// One without a volume: all that it wrote is in it.
#[test]
fn what_a_container_wrote_goes_with_it_when_it_is_made_again() {
    let (want, _) = Stack::new("whole").want("");
    let whole = |spec: &str, started: bool, mounts: &[Mount]| {
        let request = json!({"mounts": mounts, "labels": {"dev.doze.spec": spec}});
        let mut old = container(&id("01d0"), request);
        if started {
            old["started_ms"] = 5.into();
        }
        super::unseen::goes_whole(&serde_json::from_value(old).unwrap(), &want)
    };
    assert!(whole("older", true, &[]));
    assert!(!whole(&want.fingerprint(), true, &[]), "it stays");
    assert!(!whole("older", false, &[]), "it never ran");
    assert!(!whole("older", true, &[mount(&data(), AT)]));
}

#[test]
fn a_volume_goes_out_of_sight_with_its_name_and_an_unnamed_one_with_its_place() {
    let data = data();
    let both = [mount("shop-db-data", "/data"), mount(&data, AT)];
    let same = "  volume \"data\" { path = \"/data\" }\n";
    assert!(lost("same", &both, same).is_empty());
    // It is mounted by its name, wherever that is now.
    let moved = "  volume \"data\" { path = \"/else\" }\n";
    assert!(lost("moved", &both, moved).is_empty());
    let renamed = "  volume \"store\" { path = \"/data\" }\n";
    let named = unseen("shop-db-data", "data", "/data");
    assert_eq!(
        lost("renamed", &both, renamed),
        std::slice::from_ref(&named)
    );
    let over = format!("{same}  volume \"more\" {{ path = \"{AT}/\" }}\n");
    assert_eq!(lost("over", &both, &over), [unseen(&data, "", AT)]);
    let neither = format!("  volume \"more\" {{ path = \"{AT}\" }}\n");
    let mut all = [named, unseen(&data, "", AT)];
    all.sort();
    assert_eq!(lost("neither", &both, &neither), all);
    // One that the engine has no more is lost already.
    assert!(lost("gone", &[mount("shop-db-other", "/data")], "").is_empty());
}
