//! What `rm` says of the unnamed volumes that stay, and `clean --volumes` of whose they were.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::scripted::{Scripted, always, container, id, known};
use serde_json::{Value, json};

fn world(tag: &str) -> Scripted {
    let web = container("web", "exited", json!({"image": "postgres:18"}));
    let volume = |name: String, by: Vec<String>, anonymous: bool| {
        let bytes = 39 << 20;
        json!({"name": name, "bytes": bytes, "used_by": by, "anonymous": anonymous})
    };
    let all = [
        volume("6bb9".repeat(16), vec![id("web")], true),
        volume("aaaa".repeat(16), vec![id("web"), id("old")], true),
        volume("pgdata".into(), vec![id("web")], false),
    ];
    let mut script = known(&web).to_vec();
    script.push(always("volume.list", json!({"volumes": all})));
    script.push(always("container.remove", json!({"done": {}})));
    let gone = json!([{"name": "6bb9".repeat(16), "bytes": 39 << 20}, {"name": "ffff".repeat(16), "bytes": 0}]);
    let would = json!({"dry_run": true, "bytes": 39 << 20, "images": [], "volumes": gone});
    script.push(always("disk.reclaim", json!({"reclaimed": would})));
    Scripted::new(tag, &script)
}

#[test]
fn rm_names_the_unnamed_volume_that_stays_and_a_clean_up_whose_it_was() {
    let s = world("left");
    let (code, out, err) = s.dzc(&["rm", "web"]);
    assert_eq!((code, out.as_str()), (0, "  ○ web removed\n"));
    assert_eq!(
        err,
        "  web's unnamed volume 6bb96bb96bb9 stays, with 39 MB. Remove it: dzc volume rm 6bb96bb96bb9\n"
    );
    let (_, out, _) = s.dzc(&["clean", "--volumes", "--dry-run"]);
    assert!(out.contains("unnamed, of web (postgres:18)"), "{out}");
    assert!(out.contains("which it was is not known"), "{out}");
    let (_, out, _) = s.dzc(&["-o", "json", "clean", "--volumes", "--dry-run"]);
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["volumes"][0]["container"], "web");
    assert_eq!(doc["volumes"][0]["image"], "postgres:18");
    let (_, out, _) = s.dzc(&["-o", "json", "rm", "web"]);
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["volumesLeft"][0]["name"], "6bb9".repeat(16));
}

#[test]
fn rm_with_its_volumes_says_nothing_of_them() {
    let s = world("left-v");
    let (code, _, err) = s.dzc(&["rm", "-fv", "web"]);
    assert_eq!((code, err.as_str()), (0, ""));
}
