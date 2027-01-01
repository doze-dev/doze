//! What a script reads: the ids of `-q` and of `run -d`.
#![allow(clippy::unwrap_used)]

use super::scripted::{Scripted, always, container, id};
use crate::Terminals;
use serde_json::json;

fn world(tag: &str) -> Scripted {
    let all = [
        container("web", "running", json!({})),
        container("old", "exited", json!({"exit_code": 0})),
    ];
    let image = json!({
        "digest": format!("sha256:{}", "ab".repeat(32)), "references": ["docker.io/library/nginx:alpine"],
        "platform": {"os": "linux", "architecture": "arm64"}, "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1,
    });
    let volume = json!({"name": "pgdata", "bytes": 1, "used_by": [], "anonymous": false});
    Scripted::new(
        tag,
        &[
            always("container.list", json!({"containers": all})),
            always("image.list", json!({"images": [image]})),
            always("volume.list", json!({"volumes": [volume]})),
            always("container.create", json!({"container": all[0]})),
            always("container.start", json!({"container": all[0]})),
        ],
    )
}

#[test]
fn quiet_lists_print_ids_one_a_line_and_nothing_else() {
    let s = world("ids");
    let said = |args: &[&str]| {
        let (code, out, err) = s.dzc(args);
        assert_eq!((code, err.as_str()), (0, ""), "{args:?}");
        out
    };
    assert_eq!(said(&["ps", "-q"]), "web000000000\n");
    assert_eq!(said(&["ps", "-aq"]).lines().count(), 2);
    assert_eq!(said(&["images", "-q"]), "abababababab\n");
    assert_eq!(said(&["volume", "ls", "-q"]), "pgdata\n");
    assert_eq!(said(&["status", "-q"]), "", "the exit code is the answer");
}

#[test]
fn a_detached_run_gives_a_script_the_id_and_a_person_the_sentence() {
    let mut s = world("ids-run");
    let args = ["run", "-d", "nginx"];
    let (_, out, err) = s.dzc(&args);
    assert_eq!(out, format!("{}\n", id("web")));
    assert!(err.starts_with("  ● web started\n"), "{err}");
    let (_, out, err) = s.dzc(&["run", "-dq", "nginx"]);
    assert_eq!((out, err.as_str()), (format!("{}\n", id("web")), ""));
    s.term = Terminals {
        stdout: true,
        ..Terminals::default()
    };
    let (_, out, _) = s.dzc(&args);
    assert!(out.contains("web") && !out.contains(&id("web")), "{out}");
}
