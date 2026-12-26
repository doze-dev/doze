//! Starting work on tokio with one kind of task, whatever the work is.
//!
//! tokio compiles its task (the poll, the shutdown, the hand-over of the result, for each scheduler) again for each
//! future it is given: about 1.5 KB for every place that spawns, 240 KB of the command line in December 2026
//! (docs/port/weight/2026-12-25-one-sort.md). Here the work is boxed first, so tokio sees one type. That costs one
//! allocation when the work starts and none while it runs.

use std::any::Any;
use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use tokio::task::{JoinError, JoinHandle};

type Work = Pin<Box<dyn Future<Output = ()> + Send>>;
type Answer = Box<dyn Any + Send>;

/// `work` as one type for each kind of answer: what a `JoinSet` is given, or a `tokio::spawn` that is waited for.
pub fn boxed<T>(
    work: impl Future<Output = T> + Send + 'static,
) -> Pin<Box<dyn Future<Output = T> + Send>> {
    Box::pin(work)
}

/// Runs `work` on a task of its own, as `tokio::spawn` does.
pub fn spawn(work: impl Future<Output = ()> + Send + 'static) -> JoinHandle<()> {
    let work: Work = boxed(work);
    tokio::spawn(work)
}

/// Runs `work`, which may block, on a thread kept for that, as `tokio::task::spawn_blocking` does. It starts now, and
/// goes on when the handle is dropped.
pub fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Blocking<T> {
    let work: Box<dyn FnOnce() -> Answer + Send> = Box::new(move || Box::new(work()));
    Blocking {
        task: tokio::task::spawn_blocking(work),
        answer: PhantomData,
    }
}

/// Waits for the answer of [`blocking`].
#[derive(Debug)]
pub struct Blocking<T> {
    task: JoinHandle<Answer>,
    answer: PhantomData<fn() -> T>,
}

impl<T: 'static> Future for Blocking<T> {
    type Output = Result<T, Lost>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let done = ready!(Pin::new(&mut self.task).poll(cx));
        let answer = done.map_err(|e| Lost(Some(e)))?;
        Poll::Ready(answer.downcast().map(|a| *a).map_err(|_| Lost(None)))
    }
}

/// Work that ended without an answer: it panicked, or the runtime was shutting down.
#[derive(Debug)]
pub struct Lost(Option<JoinError>);

impl Lost {
    /// Whether the work was not run: the runtime was shutting down.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.as_ref().is_some_and(JoinError::is_cancelled)
    }
}

impl fmt::Display for Lost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(e) => e.fmt(f),
            None => f.write_str("the task gave another answer"),
        }
    }
}

impl std::error::Error for Lost {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[tokio::test]
    async fn the_answer_comes_back_as_it_was_given() {
        assert_eq!(blocking(|| vec![1_u8, 2]).await.unwrap(), [1, 2]);
        assert_eq!(blocking(|| Err::<(), _>("no")).await.unwrap(), Err("no"));
    }

    #[tokio::test]
    async fn work_starts_at_once_and_goes_on_without_its_handle() {
        let (tx, rx) = mpsc::channel();
        drop(blocking(move || tx.send(7)));
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok(7));
    }

    #[tokio::test]
    async fn a_panic_is_told_as_tokio_tells_it() {
        let lost = blocking(|| panic!("gone")).await.unwrap_err();
        assert!(lost.to_string().contains("panicked"), "{lost}");
    }

    #[tokio::test]
    async fn a_spawned_task_can_be_aborted() {
        let task = spawn(std::future::pending());
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
    }
}
