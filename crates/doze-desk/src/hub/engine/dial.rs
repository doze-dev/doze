//! Connecting to the engine so that one that hangs is said to: each way has a limit for what should be quick, and an act
//! that may take long (a database that stops, a container that is made) goes on for as long as the engine answers.

use std::path::Path;
use std::time::Duration;

use doze_containers_client::{Client, ConnectError};

/// What a person reads when it does not.
pub(super) const HANGS: &str = "the containers engine runs but does not answer";

/// How long it may take to greet: it takes a millisecond.
const HELLO: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 5_000 });
/// How long it may take over what it only looks up.
const LOOK: Duration = Duration::from_secs(10);
/// How often it is asked, on a connection of its own, whether it still answers, while an act is not done.
const STILL_THERE: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 10_000 });

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// For a stream that may rightly say nothing for hours: only the greeting has a limit.
pub(super) fn follow(socket: &Path) -> Result<Client, String> {
    Client::greeted_within(socket, "app", VERSION, HELLO).map_err(said)
}

/// For what the engine only looks up.
pub(super) fn look(socket: &Path) -> Result<Client, String> {
    Client::connect_within(socket, "app", VERSION, LOOK).map_err(said)
}

/// For the question whether it answers at all, all of it.
pub(super) fn ask(socket: &Path) -> Result<Client, String> {
    Client::connect_within(socket, "app", VERSION, HELLO).map_err(said)
}

/// For an act: it may take as long as it needs while the engine answers others.
pub(super) fn act(socket: &Path) -> Result<Client, String> {
    let mut c = follow(socket)?;
    let at = socket.to_owned();
    c.ask_while_waiting(STILL_THERE, move || answers(&at));
    Ok(c)
}

/// Whether it answers now, on a connection of its own.
pub(super) fn answers(socket: &Path) -> Result<(), String> {
    follow(socket).map(drop)
}

fn said(e: ConnectError) -> String {
    match e {
        ConnectError::Broken(_) => HANGS.to_owned(),
        e => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    /// Something listens there and never says a word, as a suspended engine does.
    #[test]
    fn an_engine_that_hangs_is_said_to() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("engine.sock");
        let _hangs = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let began = std::time::Instant::now();
        let said = super::answers(&socket).unwrap_err();
        assert!(said.starts_with(super::HANGS), "{said}");
        assert!(began.elapsed() < std::time::Duration::from_secs(5));
    }

    /// An act waits for as long as the engine answers others, and no longer once it does not.
    #[test]
    fn an_act_ends_when_the_engine_hangs_and_not_before() {
        use doze_containers_client::control::Op;
        let dir = tempfile::tempdir().unwrap();
        let hello = r#"{"hello": {"proto": 1, "version": "0.1.2"}}"#;
        let done = r#"{"on": "container.sleep", "frames": [{"ok": {"done": {}}}], "repeat": true}"#;
        let script = format!("{hello}\n{done}");
        let engine = doze_containers_client::fake::FakeEngine::start(dir.path(), &script).unwrap();
        engine.hold("container.sleep");
        let mut c = super::act(engine.socket()).unwrap();
        let acts = std::thread::spawn(move || {
            c.call(Op::ContainerSleep {
                container: "db".into(),
                if_unused: false,
            })
        });
        std::thread::sleep(std::time::Duration::from_millis(600));
        assert!(!acts.is_finished(), "the engine is only busy with it");
        engine.hold("hello");
        let said = acts.join().unwrap().unwrap_err().message;
        assert!(said.contains("does not answer"), "{said}");
        engine.let_go("hello");
        engine.let_go("container.sleep");
    }
}
