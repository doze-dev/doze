//! What a failed start was really about, said by whoever hosts the engine. The engine quotes a start's last log lines
//! ("listen tcp 127.0.0.1:8025: bind: address already in use"); only its host knows the machine around it (which other
//! stack holds that port, and which of its instances). A host that sets a hook ([`Engine::explain_failures_with`]) is
//! asked once per failed start, off the async threads; a line it returns goes first in the failure, so every surface
//! that shows a failure's first line (status, the app, a notification) says the cause.

use crate::engine::Engine;
use crate::error::Error;
use crate::lifecycle::Now;
use std::sync::{Arc, OnceLock};

/// How many of a run's last lines an exit's explanation reads.
const TAIL: usize = 50;
/// How much of the last of them is quoted, in characters.
const LINE: usize = 160;

/// A failure's text in, a line saying its cause out (`None`: nothing to add). It may block (a process lookup,
/// another daemon asked), and should answer within about a second.
pub type Explain = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// The hook, once set.
#[derive(Default)]
pub(crate) struct Hook(OnceLock<Explain>);

impl std::fmt::Debug for Hook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.get().is_some() {
            "Hook(set)"
        } else {
            "Hook(none)"
        })
    }
}

/// The last line of `lines` with a word in it, no longer than a row can take.
fn last_said(lines: &[String]) -> Option<String> {
    let mut last = lines.iter().rev().map(|l| l.trim());
    let last = last.find(|l| l.chars().any(char::is_alphanumeric))?;
    match last.char_indices().nth(LINE) {
        Some((at, _)) => Some(format!("{}…", last.get(..at)?)),
        None => Some(last.to_owned()),
    }
}

impl Engine {
    /// Asks `f` about each failed start from now on (once; a second call changes nothing).
    pub fn explain_failures_with(&self, f: Explain) {
        let _ = self.inner.explain.0.set(f);
    }

    /// What an exit by itself says: `text` ("exited with status 1"), with the hook's line first when the run's last
    /// lines name a cause it knows ("127.0.0.1:8025 is held by post's mail (exited with status 1)"). A process that was
    /// ready and then died on its second port (mailpit's web UI) is a crash, not a failed start. Without one, who answered at
    /// its port, when that was another ([`crate::stranger`]); else the last line it printed.
    pub(crate) async fn explained_exit(&self, name: &str, success: bool, text: String) -> String {
        if success {
            return text;
        }
        let (log, by) = self.update(|c| {
            let mut said =
                c.m.table()
                    .get(name, Now::current())
                    .into_iter()
                    .flat_map(|v| v.conditions);
            let by = said.find(|c| c.id == crate::stranger::ID).map(|c| c.title);
            (c.live.get(name).and_then(|l| l.log.clone()), by)
        });
        let Some(log) = log else { return text };
        // The pumps carry the last lines a moment after the exit is seen.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let hook = self.inner.explain.0.get().cloned();
        let read = doze_os::task::blocking(move || {
            let lines = log.recent(TAIL);
            let cause = hook.and_then(|f| f(&lines.join("\n")));
            (cause.filter(|l| !l.trim().is_empty()), last_said(&lines))
        });
        let (cause, last) = read.await.unwrap_or_default();
        match (cause.or(by), last) {
            (Some(l), _) => format!("{} ({text})", l.trim()),
            (None, Some(l)) => format!("{text}: {}", self.shown(name).text(l)),
            (None, None) => text,
        }
    }

    /// `err` with the hook's line first, when it has one.
    pub async fn explained(&self, err: Error) -> Error {
        let Some(f) = self.inner.explain.0.get().cloned() else {
            return err;
        };
        let (msg, timeout) = match &err {
            Error::Failed(m) => (m.clone(), false),
            Error::Timeout(m) => (m.clone(), true),
            _ => return err,
        };
        let asked = msg.clone();
        let line = doze_os::task::blocking(move || f(&asked))
            .await
            .ok()
            .flatten()
            .filter(|l| !l.trim().is_empty() && !msg.starts_with(l.as_str()));
        let Some(line) = line else { return err };
        let msg = format!("{}\n{msg}", line.trim());
        if timeout {
            Error::Timeout(msg)
        } else {
            Error::Failed(msg)
        }
    }
}
