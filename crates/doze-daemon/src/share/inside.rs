//! What `share` needs of the container it gives parts of: which data it holds, and a command run in it.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// How a command that did not end well ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// With a code that is not 0, after saying `said` (its last words).
    Code { code: i32, said: String },
    /// Not within its limit, after saying `said`: it was killed.
    Late { said: String },
    /// Not at all, as far as is known: the container or the engine went away, or never had it. It is no fault of the
    /// command.
    Cut(String),
}

/// A shared container, from the inside. Both block.
pub trait Inside: Send + Sync + std::fmt::Debug {
    /// Which data it holds: another word once a volume of it was deleted and made again. It wakes nothing.
    ///
    /// # Errors
    /// There is no such container yet, or the engine does not say.
    fn data(&self) -> Result<String, String>;

    /// Runs `command` to its end with `env` (`NAME=value`), and kills it at `limit`. It comes back once nothing of the
    /// command runs any more, so it may take longer than that.
    ///
    /// # Errors
    /// How it ended, when that is not with code 0.
    fn run(&self, command: &str, env: Vec<String>, limit: Duration) -> Result<(), Ended>;
}

/// One in the containers engine.
#[derive(Debug)]
pub struct InEngine {
    socket: PathBuf,
    /// Its name there.
    container: String,
    /// The container's id and the data it holds: a container mounts what it was made with, for as long as it is there.
    known: Mutex<Option<(String, String)>>,
}

impl InEngine {
    #[must_use]
    pub fn new(socket: PathBuf, container: String) -> InEngine {
        InEngine {
            socket,
            container,
            known: Mutex::default(),
        }
    }
}

impl Inside for InEngine {
    fn data(&self) -> Result<String, String> {
        let mut known = crate::lock(&self.known);
        let now = crate::container::engine::data_of(&self.socket, &self.container, known.take())?;
        *known = Some(now.clone());
        Ok(now.1)
    }

    fn run(&self, command: &str, env: Vec<String>, limit: Duration) -> Result<(), Ended> {
        crate::container::exec::run(&self.socket, &self.container, command, env, limit)
    }
}

/// The end of what a command said: its last words are why it failed.
#[derive(Debug, Default)]
pub struct Tail {
    bytes: Vec<u8>,
    /// The start of it is gone, and what is first now may be half of something.
    cut: bool,
}

impl Tail {
    /// How much is kept.
    pub const MOST: usize = 8 << 10;

    pub fn push(&mut self, more: &[u8]) {
        self.bytes.extend_from_slice(more);
        let over = self.bytes.len().saturating_sub(Tail::MOST);
        if over > 0 {
            self.bytes.drain(..over);
            self.cut = true;
        }
    }

    /// It as text, from the first whole line on; all of it when it has no line's end.
    #[must_use]
    pub fn text(&self) -> String {
        let text = String::from_utf8_lossy(&self.bytes);
        let whole = match text.split_once('\n') {
            Some((_, rest)) if self.cut => rest,
            // No line starts in it: a password may have lost its first letters, and would not be known for one.
            None if self.cut => "",
            _ => &text,
        };
        whole.to_owned()
    }
}
