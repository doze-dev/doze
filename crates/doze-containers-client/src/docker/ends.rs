//! How a container ends, from the engine's Docker events. Each says the exit code of its own time and is kept, so it is heard
//! of a container that is removed as it ends (`--rm`) too, whatever comes first. The control protocol's event says the
//! container as it is when it is read, and nothing once it has gone (engine 0.1.11).

use super::{Body, Docker, asks, read_answer};
use crate::polled::Polled;
use doze_local::LocalStream;
use std::io::{self, BufRead, BufReader};
use std::time::{Duration, Instant};

/// How long the engine may take to begin.
const BEGINS_WITHIN: Duration = Duration::from_secs(10);

/// What happened to the container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Its program ended, with this code. One that is started again may do so more than once.
    Exited(i32),
    Removed,
}

/// The events of one container, from its beginning on.
#[derive(Debug)]
pub struct Endings(BufReader<Body<BufReader<Polled>>>);

impl Docker {
    /// The endings of the container `id`, those that were too.
    ///
    /// # Errors
    /// The engine is not there, or does not begin to answer in ten seconds.
    pub fn endings(&self, id: &str) -> io::Result<Endings> {
        // {"container":["ID"],"event":["die","destroy"]}
        let filters = format!(
            "%7B%22container%22%3A%5B%22{id}%22%5D%2C%22event%22%3A%5B%22die%22%2C%22destroy%22%5D%7D"
        );
        let mut to = LocalStream::connect(&self.socket)?;
        let path = format!("/events?since=0&filters={filters}");
        asks(&mut to, "GET", &path, "")?;
        let mut from = Polled::new(to, None);
        from.until = Some(Instant::now() + BEGINS_WITHIN);
        let mut body = read_answer(BufReader::new(from))?;
        // It ends when it ends.
        body.from.get_mut().until = None;
        Ok(Endings(BufReader::new(body)))
    }
}

impl Endings {
    /// Waits for the next; `None`: the engine says no more.
    ///
    /// # Errors
    /// The engine went away, or says what is no event.
    pub fn after(&mut self) -> io::Result<Option<Ended>> {
        let mut line = Vec::new();
        loop {
            line.clear();
            if self.0.read_until(b'\n', &mut line)? == 0 {
                return Ok(None);
            }
            if let Some(ended) = read(&line)? {
                return Ok(Some(ended));
            }
        }
    }
}

/// One event; `None`: it is of something else.
fn read(line: &[u8]) -> io::Result<Option<Ended>> {
    let event: serde_json::Value = serde_json::from_slice(line).map_err(io::Error::other)?;
    let code = || {
        let said = event.get("Actor")?.get("Attributes")?.get("exitCode")?;
        said.as_str()?.parse().ok().map(Ended::Exited)
    };
    Ok(match event.get("Action").and_then(|a| a.as_str()) {
        Some("die") => code(),
        Some("destroy") => Some(Ended::Removed),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_says_its_code_and_one_without_is_passed_over() {
        let said = |line: &str| read(line.as_bytes());
        let die = r#"{"Type":"container","Action":"die","Actor":{"ID":"5","Attributes":{"exitCode":"6"}}}"#;
        assert_eq!(said(die).unwrap(), Some(Ended::Exited(6)));
        assert_eq!(
            said(r#"{"Action":"destroy"}"#).unwrap(),
            Some(Ended::Removed)
        );
        for other in [
            r#"{"Action":"die"}"#,
            r#"{"Action":"die","Actor":{"Attributes":{"exitCode":"x"}}}"#,
            r#"{"Action":"start"}"#,
        ] {
            assert_eq!(said(other).unwrap(), None, "{other}");
        }
        assert!(said("no event").is_err());
    }
}
