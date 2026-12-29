//! `inspect` against the scripted engine.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::scripted::{Scripted, always, container, known};
use serde_json::{Value, json};

/// The live view hides these until it is asked (`doze_containers_view::secrets`); a command's output is what was asked for.
#[test]
fn it_prints_the_values_as_they_are() {
    let env = json!(["POSTGRES_PASSWORD=s3cret", "URL=postgres://a:s3cret@db/app"]);
    let request = json!({"env": env, "cmd": ["valkey-server", "--requirepass", "s3cret"]});
    let web = container("web", "running", json!({"request": request}));
    let mut lines = vec![always("container.list", json!({"containers": [web]}))];
    lines.extend(known(&web));
    let s = Scripted::new("inspect", &lines);
    let (code, out, _) = s.dzc(&["inspect", "web"]);
    assert_eq!(code, 0);
    let doc: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["request"]["env"], env, "{out}");
    assert!(!out.contains(doze_containers_view::secrets::MASK), "{out}");
}

/// A container between two tries is `restarting` in every document, as in the list.
#[test]
fn one_that_is_started_again_is_restarting() {
    let request = json!({"restart": "Always"});
    let more = json!({"request": request, "exit_code": 1});
    let web = container("web", "exited", more);
    let mut lines = vec![always("container.list", json!({"containers": [web]}))];
    lines.extend(known(&web));
    let s = Scripted::new("inspect-again", &lines);
    let read = |args: &[&str]| -> Value { serde_json::from_str(&s.dzc(args).1).unwrap() };
    let one = read(&["inspect", "web"]);
    let all = read(&["ls", "-a", "-o", "json"]);
    assert_eq!(one["dockerState"], "restarting", "{one}");
    assert_eq!(all["items"][0]["dockerState"], "restarting", "{all}");
    assert_eq!(all["items"][0]["state"], one["state"]);
}
