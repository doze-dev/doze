//! `stop` of a container that its restart policy is about to start again. The engine answers that it is not running, and
//! starts it all the same (engine 0.1.11): so it is started here and stopped at once, which the engine keeps. An engine
//! that takes the stop is never asked for more.

use crate::place::Conn;
use doze_containers_client::ErrorCode;
use doze_containers_client::control::{Answer, Op};
use doze_containers_view::problem::{self, Problem};
use doze_containers_view::{Container, Invocation, verbs};

/// How often it may end by itself before the stop comes.
const TRIES: usize = 5;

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
