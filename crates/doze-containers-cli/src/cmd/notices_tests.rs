//! What needs the person, in `status` and `doctor`, against the scripted engine.
#![allow(clippy::unwrap_used)]

use super::scripted::{Scripted, always, container, id};
use serde_json::{Value, json};
use std::time::Duration;

const OTHER: &str = "The virtual machine is still that of 0.1.11, and the engine is 0.1.13: what 0.1.13 repairs in it \
                     holds once it has started anew";

fn engine(vm: &str, needs: &Value) -> Value {
    json!({"vm": vm, "footprint_bytes": 0, "running": 1, "version": "0.1.13", "since_ms": 1, "needs_you": needs})
}

fn standing() -> Value {
    json!([
        {"code": "host", "message": OTHER, "hint": "dzc sleep --force, then start your containers again",
         "kind": "other-machine", "since_ms": 1},
        {"code": "host", "message": "api keeps exiting: exit code 1, 3 times in 40 s", "kind": "container-keeps-exiting",
         "subject": id("api"), "since_ms": 2},
        {"code": "host", "message": "pg is kept on another disk", "hint": "connect the disk",
         "kind": "volume-elsewhere", "subject": "pg", "since_ms": 3},
    ])
}

fn world(tag: &str, more: &[String]) -> Scripted {
    let api = container("api", "exited", json!({"exit_code": 1}));
    let mut script = vec![
        always(
            "engine.status",
            json!({"engine": engine("awake", &standing())}),
        ),
        always("container.list", json!({"containers": [api]})),
    ];
    script.extend_from_slice(more);
    Scripted::new(tag, &script)
}

/// Each on lines of its own, with the command where there is one; a kind this program does not know by the engine's words.
#[test]
fn status_says_what_needs_you_and_the_way_on() {
    let (code, out, err) = world("notices", &[]).dzc(&["status"]);
    assert_eq!(code, 0, "{err}");
    let want = "  notice   The virtual machine is still that of 0.1.11, and the engine is 0.1.13
           what 0.1.13 repairs in it holds once it has started anew
           dzc sleep --force, then dzc start NAME for each container that ran, also one with --restart always (doze starts those of its projects itself, when they are used)
  notice   api keeps exiting
           exit code 1, 3 times in 40 s
           dzc logs api
  notice   pg is kept on another disk
           connect the disk
";
    assert!(out.contains(want), "{out}");
    for key in ["other-machine", "volume-elsewhere", "keeps-exiting"] {
        assert!(!out.contains(key), "{key}: {out}");
    }
}

#[test]
fn a_program_reads_them_from_the_document() {
    let (_, out, _) = world("notices-json", &[]).dzc(&["status", "-o", "json"]);
    let doc: Value = serde_json::from_str(&out).unwrap();
    let all = doc["needsYou"].as_array().unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[0]["message"], OTHER);
    assert_eq!(all[1]["fix"], "dzc logs api");
}

#[test]
fn doctor_warns_of_each() {
    let (_, out, _) = world("notices-doctor", &[]).dzc(&["doctor", "--quick"]);
    // The lines are as wide as the window lets them be: read as one.
    let said = out.split_whitespace().collect::<Vec<_>>().join(" ");
    for want in [
        "! notice The virtual machine is still that of 0.1.11",
        "dzc sleep --force, then dzc start NAME for each container that ran",
        "! notice api keeps exiting: exit code 1, 3 times in 40 s dzc logs api",
        "! notice pg is kept on another disk connect the disk",
    ] {
        assert!(said.contains(want), "{want}: {out}");
    }
    assert!(!out.contains("other-machine"), "{out}");
}

/// While it is watched, the engine's events alone keep them: its views may come without.
#[test]
fn a_watch_keeps_them_until_each_is_taken_back() {
    let mut view = engine("waking", &json!([]));
    view["seq"] = 1.into();
    view["at_ms"] = 5.into();
    view["event"] = "engine".into();
    let ended = json!({"seq": 2, "at_ms": 6, "event": "needs-you", "code": "host", "message": "",
        "kind": "other-machine", "cleared": true});
    let events = json!([{"ok": {"done": {}}}, {"event": view}, {"event": ended}]);
    let line = json!({"on": "events", "frames": events}).to_string();
    let mut s = world("notices-watch", &[line]);
    s.presses = vec![Duration::from_secs(1)];
    let (_, out, _) = s.dzc(&["status", "-w"]);
    let frames: Vec<&str> = out.split("\n\n").collect();
    let still = |f: &&str| f.contains("still that of 0.1.11");
    assert!(
        frames.iter().any(|f| f.contains("waking") && still(f)),
        "{out}"
    );
    assert!(
        frames
            .iter()
            .any(|f| f.contains("api keeps exiting") && !still(f)),
        "{out}"
    );
}
