//! `stop` of a container that its restart policy is about to start again. The engine answers that it is not running, and
//! starts it all the same (as of engine 0.1.13): so it is started here and stopped at once, which the engine keeps. An engine
//! that takes the stop is never asked for more. Whether its tries are used up is Docker's `inspect` to say, for the control
//! protocol does not.

use crate::place::{Conn, Place};
use doze_containers_client::ErrorCode;
use doze_containers_client::control::{Answer, Op};
use doze_containers_client::docker::{Docker, Ends};
use doze_containers_view::problem::{self, Problem};
use doze_containers_view::{Container, Invocation, restarting, verbs};
use std::cell::Cell;
use std::time::{Duration, Instant};

/// How often it may end by itself before the stop comes.
const TRIES: usize = 5;

/// How long the engine may take to say how often it tried.
const SOON: Duration = Duration::from_secs(5);

/// Whether `c`, which the engine says does not run, is about to be started again.
pub(super) fn is(place: &Place, c: &Container) -> bool {
    let Some(most) = restarting::tries(c) else {
        return restarting::is(c);
    };
    let (from, late) = (Instant::now(), Cell::new(false));
    let asked = || {
        late.set(from.elapsed() > SOON);
        late.get()
    };
    let ends = Ends {
        asked: &asked,
        says: "the engine did not say it in time",
    };
    let tries = Docker::at(place.docker_socket()).tries(&c.id, ends);
    // Not known: as if it were, for "stopped" would be the wrong thing to say of one that starts again.
    tries.map_or(true, |t| t.waits || t.made < most)
}

/// Stops `c`, which is between two tries.
pub(super) fn stop(conn: &mut Conn, c: &Container, inv: &Invocation) -> Result<Container, Problem> {
    let container = || c.id.clone();
    for _ in 0..TRIES {
        match conn.try_call(Op::ContainerStart {
            container: container(),
        }) {
            Ok(_) => {}
            // The policy was first.
            Err(f) if f.code == ErrorCode::Unchanged => {}
            Err(f) => return Err(problem::fault(&f)),
        }
        match conn.try_call(Op::ContainerStop {
            container: container(),
            grace_secs: Some(0),
        }) {
            Ok(Answer::Container(now)) => return Ok((*now).into()),
            Ok(_) => return Err(problem::unexpected("container.stop")),
            Err(f) if f.code == ErrorCode::Unchanged => {}
            Err(f) => return Err(problem::fault(&f)),
        }
    }
    Err(verbs::ends_too_soon(&c.name, inv))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use crate::cmd::scripted::{Scripted, container, known, refuses};
    use serde_json::json;

    fn looping() -> serde_json::Value {
        let request = json!({"restart": "Always"});
        container("api", "exited", json!({"exit_code": 1, "request": request}))
    }

    fn once(op: &str, frame: serde_json::Value) -> String {
        json!({"on": op, "frames": [frame]}).to_string()
    }

    #[test]
    fn a_stop_between_two_tries_ends_the_loop() {
        let c = looping();
        let mut script = known(&c).to_vec();
        let no = json!({"err": {"code": "unchanged", "message": "not running"}});
        let ok =
            json!({"ok": {"container": container("api", "exited", json!({"exit_code": 137}))}});
        // Not running at first; ended again before the stop once; then caught.
        script.extend([no.clone(), no, ok].map(|f| once("container.stop", f)));
        script.push(super::super::scripted::always(
            "container.start",
            json!({"container": c}),
        ));
        let s = Scripted::new("tries", &script);
        let (code, out, err) = s.dzc(&["stop", "api"]);
        assert_eq!((code, err.as_str()), (0, ""), "{out}");
        assert!(out.contains("api stopped"), "{out}");
        assert_eq!(s.asked("container.start").len(), 2);
    }

    /// `on-failure:3`, whose tries only Docker's inspect tells: a stop ends the loop while there are some left, and has
    /// nothing to do once there are none.
    #[test]
    fn whether_a_try_is_left_decides_what_a_stop_does() {
        for (made, said, starts) in [(1, "api stopped", 1), (3, "api was already stopped", 0)] {
            let c = container(
                "api",
                "exited",
                json!({"exit_code": 1, "request": {"restart": {"OnFailure": {"max_retries": 3}}}}),
            );
            let mut script = known(&c).to_vec();
            let no = json!({"err": {"code": "unchanged", "message": "not running"}});
            let ok = json!({"ok": {"container": container("api", "exited", json!({}))}});
            script.extend([no, ok].map(|f| once("container.stop", f)));
            script.push(super::super::scripted::always(
                "container.start",
                json!({"container": c}),
            ));
            let tries = json!({"RestartCount": made, "State": {"Restarting": false}});
            script.push(
                json!({"on": "docker", "when": {"path": "/json"}, "repeat": true, "frames": [tries]})
                    .to_string(),
            );
            let s = Scripted::new(&format!("made-{made}"), &script);
            let (code, out, err) = s.dzc(&["stop", "api"]);
            assert_eq!((code, err.as_str()), (0, ""));
            assert!(out.contains(said), "{made}: {out}");
            assert_eq!(s.asked("container.start").len(), starts);
        }
    }

    #[test]
    fn one_that_never_stays_up_long_enough_is_said() {
        let c = looping();
        let mut script = known(&c).to_vec();
        script.push(refuses("container.stop", "unchanged", "not running"));
        script.push(super::super::scripted::always(
            "container.start",
            json!({"container": c}),
        ));
        let s = Scripted::new("soon", &script);
        let (code, _, err) = s.dzc(&["stop", "api"]);
        assert_eq!(code, 1, "{err}");
        assert!(
            err.contains("api ends before it can be stopped, and is started again"),
            "{err}"
        );
        assert!(err.contains("fix: dzc rm -f api"), "{err}");
    }
}
