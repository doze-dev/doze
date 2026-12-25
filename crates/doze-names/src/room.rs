//! How many connections the front door holds at once, and how long it waits for one that says nothing.
//!
//! Each takes two of the process's files (the client's and the backend's), and the process that fronts the names also
//! answers their lookups and reads the registry: a browser with a few hundred connections must not use up the files
//! those need. So there is one number for both ports, worked out from what the process may open. When it is reached,
//! new connections wait in the system's queue, and those that are only being kept for later are let go.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::time::Instant;

/// Of the files the process may open, one in this many connections: two files each, so at most half of them.
const FILES_EACH: u64 = 4;
/// Never fewer connections than this, however low the limit, and never more than this, however high.
const PLACES: (u64, u64) = (16, 1024);

/// How long the front door waits.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Waits {
    /// For a request's headers, and between two requests of a connection that is kept.
    pub(crate) headers: Duration,
    /// For each half of a TLS handshake.
    pub(crate) handshake: Duration,
    /// A connection is left alone for this long before it is let go to make room: its request may be on the way.
    pub(crate) fresh: Duration,
    /// After a connection could not be accepted (no file left, most often): trying again at once would keep the
    /// thread busy with nothing but failing.
    pub(crate) refused: Duration,
}

impl Default for Waits {
    fn default() -> Waits {
        Waits {
            headers: Duration::from_secs(30),
            handshake: Duration::from_secs(10),
            fresh: Duration::from_secs(1),
            refused: Duration::from_millis(100),
        }
    }
}

/// How many connections a process that may have `files` open holds; as many as ever where it cannot be told.
pub(crate) fn places(files: Option<u64>) -> usize {
    let n = files.map_or(PLACES.1, |f| (f / FILES_EACH).clamp(PLACES.0, PLACES.1));
    usize::try_from(n).unwrap_or(16)
}

/// The connections' places, shared by the front door's two ports.
#[derive(Debug, Clone)]
pub(crate) struct Room {
    places: Arc<Semaphore>,
    crowded: Arc<watch::Sender<()>>,
    pub(crate) waits: Waits,
}

impl Room {
    pub(crate) fn new(places: usize, waits: Waits) -> Room {
        Room {
            places: Arc::new(Semaphore::new(places)),
            crowded: Arc::new(watch::channel(()).0),
            waits,
        }
    }

    /// A place, as soon as there is one. While there is none, every connection is told, and those with no request
    /// under way give theirs up. `None` only when the room is closed, which it never is.
    pub(crate) async fn place(&self) -> Option<OwnedSemaphorePermit> {
        loop {
            let place = self.places.clone().acquire_owned();
            tokio::pin!(place);
            // One that is there is taken without telling anybody.
            let now = tokio::time::timeout(Duration::ZERO, place.as_mut()).await;
            if let Ok(p) = now {
                return p.ok();
            }
            self.crowded.send_replace(());
            if let Ok(p) = tokio::time::timeout(self.waits.fresh, place).await {
                return p.ok();
            }
        }
    }

    /// Ends when the room is crowded and the connection that asks has had its time ([`Waits::fresh`]).
    pub(crate) fn crowded(&self) -> impl Future<Output = ()> + use<> {
        let (mut told, since, fresh) = (self.crowded.subscribe(), Instant::now(), self.waits.fresh);
        async move {
            if told.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
            tokio::time::sleep_until(since + fresh).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_of_the_files_at_most_are_the_connections() {
        for (files, want) in [
            (Some(0), 16),
            (Some(64), 16),
            (Some(256), 64),
            (Some(4096), 1024),
            (Some(u64::MAX), 1024),
            (None, 1024),
        ] {
            assert_eq!(places(files), want, "{files:?}");
        }
    }
}
