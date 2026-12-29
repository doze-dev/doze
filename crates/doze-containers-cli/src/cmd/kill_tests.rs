//! `kill` and `rmi` against the scripted engine, and Docker's commands that are not here.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::scripted::{Scripted, always, container, id, known, refuses};
use serde_json::json;

fn world(tag: &str) -> Scripted {
    let stack = json!({"owner": {"kind": "doze-stack", "stack": "shop", "block": "db"}});
    let all = [
        container("web", "running", json!({})),
        container("old", "exited", json!({"exit_code": 0})),
        container("nap", "asleep", json!({})),
        container("db", "running", stack),
    ];
    let mut script: Vec<String> = all.iter().flat_map(known).collect();
    script.push(always("container.signal", json!({"done": {}})));
    script.push(always("container.list", json!({"containers": all})));
    let image = json!({
        "digest": format!("sha256:{}", "ab".repeat(32)), "references": ["docker.io/library/nginx:alpine"],
        "platform": {"os": "linux", "architecture": "arm64"}, "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1,
        "used_by": [id("web"), id("old")],
    });
    script.push(always("image.list", json!({"images": [image]})));
    Scripted::new(tag, &script)
}

#[test]
fn kill_sends_the_signal_named_and_kill_when_none_is() {
    let s = world("kill");
    let (code, out, err) = s.dzc(&["kill", "-s", "HUP", "web", "db"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(
        out,
        "  ● web was sent the signal\n  ● db was sent the signal\n"
    );
    let (code, out, _) = s.dzc(&["kill", "web"]);
    assert_eq!((code, out.as_str()), (0, "  ○ web killed\n"));
    let sent: Vec<_> = s
        .asked("container.signal")
        .iter()
        .map(|r| r["signal"].clone())
        .collect();
    assert_eq!(sent, ["HUP", "HUP", "KILL"]);
}

/// An engine whose machine hangs takes the signal and says nothing.
#[test]
fn a_kill_that_gets_no_answer_says_so_and_ends() {
    let s = world("kill-hangs");
    s.engine.hold("container.signal");
    let (code, _, err) = s.dzc(&["kill", "web"]);
    assert_eq!(code, 10, "{err}");
    assert!(
        err.contains("did not say in 1 s that web got the signal")
            && err.contains("fix: dzc engine stop --force"),
        "{err}"
    );
}

/// An engine that is frozen takes the connection and says no hello: each of these ends, and so does the advice.
#[test]
fn nothing_waits_for_ever_for_an_engine_that_does_not_say_hello() {
    let s = world("no-hello");
    s.engine.hold("hello");
    for args in [&["ps"][..], &["kill", "web"], &["exec", "web", "ls"]] {
        let since = std::time::Instant::now();
        let (code, _, err) = s.dzc(args);
        assert_eq!(code, 10, "{args:?}: {err}");
        assert!(since.elapsed().as_secs() < 9, "{args:?}");
        assert!(err.contains("but does not answer"), "{err}");
        // Who hangs, and what ends it.
        let pid = format!("kill -9 {} ends it", std::process::id());
        assert!(
            cfg!(not(target_os = "macos")) || err.contains(&pid),
            "{err}"
        );
    }
    let (code, out, _) = s.dzc(&["doctor"]);
    assert_eq!(code, 1);
    assert!(out.contains("does not answer"), "{out}");
}

#[test]
fn kill_is_not_asked_for_what_has_no_process_or_belongs_to_a_stack() {
    let s = world("kill-no");
    for (name, said, fix) in [
        ("old", "old is stopped", "fix: dzc start old"),
        ("nap", "nap is asleep", "fix: dzc stop nap"),
        ("db", "belongs to the stack shop", "fix: dzc stop db"),
    ] {
        let (code, _, err) = s.dzc(&["kill", name]);
        assert_eq!(code, 1);
        assert!(err.contains(said) && err.contains(fix), "{err}");
    }
    assert!(s.asked("container.signal").is_empty());
}

#[test]
fn rmi_removes_by_name_and_names_the_containers_that_keep_one() {
    let mut s = world("rmi");
    s.engine
        .answer(&always("image.remove", json!({"done": {}})))
        .unwrap();
    let (code, out, _) = s.dzc(&["rmi", "alpine", "redis:8"]);
    assert_eq!(
        (code, out.as_str()),
        (0, "  · alpine removed\n  · redis:8 removed\n")
    );
    s = world("rmi-used");
    s.engine
        .answer(&refuses(
            "image.remove",
            "conflict",
            "conflict: unable to remove",
        ))
        .unwrap();
    let (code, _, err) = s.dzc(&["rmi", "nginx:alpine"]);
    assert_eq!(code, 1);
    assert!(
        err.contains("nginx:alpine stays: old, web are made from it"),
        "{err}"
    );
    assert!(err.ends_with("fix: dzc rm old web\n"), "{err}");
}

#[test]
fn a_command_of_dockers_says_who_does_it() {
    let s = world("elsewhere");
    let (code, _, err) = s.dzc(&["build", "-t", "x", "."]);
    assert_eq!(code, 2);
    assert_eq!(
        err,
        "error[DZ0101]: there is no command `build`\n  Docker's own client does it, with this engine once \
         this shell points at it\n  fix: eval \"$(dzc shell-init)\"\n       docker build …\n"
    );
    let (_, _, err) = s.dzc(&["volume", "prune"]);
    assert!(err.ends_with("fix: dzc clean --volumes\n"), "{err}");
}
