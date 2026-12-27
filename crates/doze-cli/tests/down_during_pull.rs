//! `doze down` in a second terminal while `doze up` waits for an image, which can take half an hour: it stops the stack at
//! once, and the `up` says that it did. Real daemons in a doze home of their own; the containers engine is a scripted one
//! whose pull never ends.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;
#[allow(dead_code)]
#[path = "support/two.rs"]
mod two;

use std::process::{Child, Stdio};
use std::time::{Duration, Instant};
use two::Two;

/// It has no image, and a pull says nothing more once it began.
const ENGINE: &str = r#"{"hello": {"proto": 1, "version": "0.1.11"}}
{"on": "container.inspect", "repeat": true, "frames": [{"err": {"code": "not-found", "message": "no such container"}}]}
{"on": "volume.list", "repeat": true, "frames": [{"ok": {"volumes": []}}]}
{"on": "image.list", "repeat": true, "frames": [{"ok": {"images": []}}]}
{"on": "image.pull", "repeat": true, "frames": [{"ok": {"done": {}}}]}"#;

fn until(what: &str, f: impl Fn() -> bool) {
    let from = Instant::now();
    while !f() {
        assert!(from.elapsed() < Duration::from_secs(30), "never: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What `up` said, once it is over; `None` when it is not over in time.
fn over(mut up: Child) -> Option<(bool, String)> {
    let from = Instant::now();
    while up.try_wait().unwrap().is_none() {
        if from.elapsed() > Duration::from_secs(20) {
            let _ = up.kill();
            let _ = up.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let out = up.wait_with_output().unwrap();
    let text = [out.stdout, out.stderr].concat();
    Some((
        out.status.success(),
        String::from_utf8_lossy(&text).into_owned(),
    ))
}

#[test]
fn down_does_not_wait_for_the_image_of_an_up() {
    if !setup::sockets() {
        return;
    }
    for shared in ["", "  shared = true\n"] {
        let two = Two::on(ENGINE);
        let hcl = format!(
            "stack = \"market\"\n\ncontainer \"db\" {{\n  image = \"postgres:18\"\n  port  = {}\n{shared}}}\n",
            two.1
        );
        std::fs::write(two.config("market"), hcl).unwrap();
        let up = two
            .command("market", &["up"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        until("the pull begins", || two.2.open("image.pull") == 1);
        let from = Instant::now();
        let down = std::thread::scope(|s| {
            let down = s.spawn(|| two.ok("market", &["down"]));
            // On a doze that waits, the image never comes: end the pull, so that the test does.
            while !down.is_finished() {
                if from.elapsed() > Duration::from_secs(20) {
                    let gone = r#"{"err": {"code": "internal", "message": "the line went away"}}"#;
                    two.2
                        .push("image.pull", &serde_json::from_str(gone).unwrap());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            down.join().unwrap()
        });
        let took = from.elapsed();
        assert!(took < Duration::from_secs(15), "{took:?}: {down}");
        assert!(down.contains("doze stopped"), "{down}");
        let (ok, said) = over(up).expect("up goes on without a stack");
        assert!(!ok, "{said}");
        assert!(said.contains("the stack was stopped"), "{said}");
    }
}
