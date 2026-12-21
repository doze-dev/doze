//! The engine's settings through the hub: read (`engine.settings`) and changed (`engine.configure`), each on a
//! connection of its own, and kept in the engine's state so that every page reads the one answer. Neither wakes
//! anything, and a read never starts a daemon that is not running.

use doze_containers_client::control::{Configure, Op};

use crate::containers::settings::Kept;
use crate::hub::Hub;
use crate::stack::lock;

impl Hub {
    /// Reads the engine's settings and keeps them (`EngineState::settings`): call it off the UI thread, when the
    /// Engine page opens or `containers::settings::stale` says so, never on a timer. An engine from before it had
    /// settings is kept as [`Kept::TooOld`]; when nothing answers, what was kept stays. A fixed state says its own.
    pub fn engine_settings(&self) {
        #[cfg(unix)]
        if let Ok(socket) = self.engine_socket()
            && let Some(kept) = read(socket)
        {
            self.keep(kept);
        }
    }

    /// `engine.configure`: changes the settings `change` names and keeps the engine's answer, the settings after
    /// it. It wakes nothing: a size waits for the VM's next start, and the answer says so. Call it off the UI thread.
    ///
    /// # Errors
    /// The engine's refusal in its own words, or that nothing answers.
    pub fn engine_configure(&self, change: Configure) -> Result<(), String> {
        use doze_containers_client::control::Answer;
        match self.engine_answer(Op::EngineConfigure(Box::new(change)))? {
            Answer::Settings(v) => {
                self.keep(Kept::Known(v));
                Ok(())
            }
            _ => Err("the engine answered the change with something else".to_owned()),
        }
    }

    /// Keeps `kept`, and tells the hub's loop when it differs from what was kept.
    fn keep(&self, kept: Kept) {
        let mut state = lock(&self.shared.engine);
        if state.settings == kept {
            return;
        }
        state.settings = kept;
        drop(state);
        #[cfg(unix)]
        super::socket::tell(&self.shared);
    }
}

/// `engine.settings` on a connection of its own. `None` when no daemon runs (one is never started for a look) or
/// nothing answers; an engine that refuses the op as invalid does not know it: it is too old.
#[cfg(unix)]
fn read(socket: &std::path::Path) -> Option<Kept> {
    use doze_containers_client::control::Answer;
    use doze_containers_client::{Client, ErrorCode};
    if !super::socket::daemon_runs(socket) {
        return None;
    }
    let mut c = Client::connect_as(socket, "app", env!("CARGO_PKG_VERSION")).ok()?;
    match c.call(Op::EngineSettings) {
        Ok(Answer::Settings(v)) => Some(Kept::Known(v)),
        Err(f) if f.code == ErrorCode::Invalid => Some(Kept::TooOld),
        Ok(_) | Err(_) => None,
    }
}

#[cfg(all(test, unix))]
#[path = "settings_tests.rs"]
mod tests;
