//! Heavy jobs on the blocking pool take turns, so open and close always find a thread.
//!
//! doze-aws bounds its blocking pool (eight threads, `doze-aws/src/run.rs`): every service opens and closes there, and so does the
//! bulk and CPU work that must not run on the event loop (an RSA key made or used, a Lambda package unpacked, an S3 copy or upload
//! batch, a compaction). Unbounded, eight such jobs at once hold every thread, and a service reaped while idle looks hung when it is
//! next opened; an open that awaited one of them would wait forever. [`heavy`] runs a job on the pool only once it holds one of
//! [`HEAVY_TURNS`] turns: the others wait on the event loop (a waiting job holds no thread), so the rest of the pool stays free for
//! open, close and short jobs.

use tokio::sync::Semaphore;
use tokio::task::JoinError;

/// How many heavy jobs run at once, in the whole process: half of doze-aws's blocking pool.
pub const HEAVY_TURNS: usize = 4;

static TURNS: Semaphore = Semaphore::const_new(HEAVY_TURNS);

/// Runs `job` on the blocking pool once a turn is free (see the module), and answers what it returns, as
/// [`tokio::task::spawn_blocking`] does. The turn is held by the job itself, so a caller that stops waiting does not let another
/// start beside it.
///
/// # Errors
/// The job panicked, or the runtime stopped before it ran.
pub async fn heavy<T: Send + 'static>(
    job: impl FnOnce() -> T + Send + 'static,
) -> Result<T, JoinError> {
    // WHY: the semaphore is never closed, so `acquire` cannot fail; a closed one would only mean running without a turn.
    let turn = TURNS.acquire().await.ok();
    tokio::task::spawn_blocking(move || {
        let _turn = turn;
        job()
    })
    .await
}

/// How many heavy jobs could start now (for tests).
#[doc(hidden)]
#[must_use]
pub fn free_turns() -> usize {
    TURNS.available_permits()
}

#[cfg(test)]
mod tests;
