//! `exec` and `logs` against the scripted engine.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::cmd::scripted::{Scripted, container, id, known, refuses};
use serde_json::json;

fn stopped(tag: &str, phase: &str) -> Scripted {
    let web = container("web", phase, json!({"exit_code": 137}));
    let mut script = known(&web).to_vec();
    let said = format!("Container {} is not running", id("web"));
    script.push(refuses("container.exec", "conflict", &said));
    let rm = "cannot remove container \"web\": container is running: stop the container before removing or force remove";
    script.push(refuses("container.remove", "conflict", rm));
    Scripted::new(tag, &script)
}

#[test]
fn a_command_in_a_stopped_container_says_so_and_offers_its_start() {
    let (code, out, err) = stopped("exec-stopped", "exited").dzc(&["exec", "web", "ls"]);
    assert_eq!((code, out.as_str()), (1, ""));
    let said = "error[DZ0712]: web is stopped, so nothing runs in it\n  fix: dzc start web\n";
    assert_eq!(err, said);
    let (_, _, err) = stopped("exec-made", "created").dzc(&["exec", "web", "ls"]);
    assert!(
        err.contains("web was made and has not been started"),
        "{err}"
    );
}

#[test]
fn removal_by_force_is_advised_only_of_a_container_that_runs() {
    let (code, _, err) = stopped("rm-running", "running").dzc(&["rm", "web"]);
    assert_eq!(code, 1);
    assert!(err.ends_with("  fix: dzc rm -f web\n"), "{err}");
    // One that is not running was refused for something else, which force is no answer to.
    let (_, _, err) = stopped("rm-other", "exited").dzc(&["rm", "web"]);
    assert!(!err.contains("rm -f"), "{err}");
    let (_, _, err) = stopped("exec-paused", "paused").dzc(&["exec", "web", "ls"]);
    assert!(!err.contains("rm -f"), "{err}");
}
