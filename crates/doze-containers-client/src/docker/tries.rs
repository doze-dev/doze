//! Whether a container that ended is to be started again by its restart policy, as Docker's `inspect` tells it: the control
//! protocol has no word for that (engine 0.1.11).

use super::{Docker, Ends};
use std::io::{self, Read as _};

/// The tries of a restart policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tries {
    /// How often it was started again since a person started it.
    pub made: u32,
    /// It waits for the next one. An engine up to 0.1.11 never says so.
    pub waits: bool,
}

impl Docker {
    /// The tries of the container `id`.
    ///
    /// # Errors
    /// As [`Docker::get`], or an answer that does not say it.
    pub fn tries(&self, id: &str, ends: Ends<'_>) -> io::Result<Tries> {
        let mut said = Vec::new();
        let path = format!("/containers/{id}/json");
        self.get(&path, ends)?.read_to_end(&mut said)?;
        read(&said).ok_or_else(|| io::Error::other("the containers engine did not say its tries"))
    }
}

fn read(said: &[u8]) -> Option<Tries> {
    let said: serde_json::Value = serde_json::from_slice(said).ok()?;
    let waits = said.get("State")?.get("Restarting")?.as_bool()?;
    let made = said.get("RestartCount")?.as_u64()?;
    Some(Tries {
        made: u32::try_from(made).unwrap_or(u32::MAX),
        waits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_read_from_dockers_inspect() {
        let said = br#"{"Id": "5", "RestartCount": 2, "State": {"Status": "exited", "Restarting": false}}"#;
        let want = Tries {
            made: 2,
            waits: false,
        };
        assert_eq!(read(said), Some(want));
        assert_eq!(read(b"{}"), None);
        assert_eq!(read(b""), None);
    }
}
