//! Starting work on tokio with one kind of task, whatever the work is.
//!
//! tokio compiles its task (the poll, the shutdown, the hand-over of the result, for each scheduler) again for each
//! future it is given: about 1.5 KB for every place that spawns, 240 KB of the command line in December 2026.
//! Here the work is boxed first, so tokio sees one type. That costs one
//! allocation when the work starts and none while it runs.

use std::any::Any;
use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use tokio::sync::oneshot;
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

/// Runs `work`, which waits for another program, on a thread of its own called `name`. It starts now, and goes on when
/// nobody waits for the answer any more.
///
/// A daemon has few of the threads that [`blocking`] uses, for work that is short. A wait there is a wait for everything
/// the daemon serves, and another program may hang. A thread of its own is made for the wait and gone with it, and nobody
/// waits for it when the runtime ends.
pub fn apart<T: Send + 'static>(
    name: &'static str,
    work: impl FnOnce() -> T + Send + 'static,
) -> Apart<T> {
    let (tell, told) = oneshot::channel();
    let made = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            let _ = tell.send(work());
        });
    Apart {
        name,
        told: made.map(|_| told).map_err(|e| e.to_string()),
    }
}

/// Waits for the answer of [`apart`]: `Err`, in words, when there was no thread to be had or `work` panicked.
#[derive(Debug)]
pub struct Apart<T> {
    name: &'static str,
    told: Result<oneshot::Receiver<T>, String>,
}

impl<T> Future for Apart<T> {
    type Output = Result<T, String>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let name = self.name;
        match &mut self.told {
            Ok(told) => {
                let said = ready!(Pin::new(told).poll(cx));
                Poll::Ready(said.map_err(|_| format!("the {name} broke off")))
            }
            Err(why) => Poll::Ready(Err(format!("no thread for the {name}: {why}"))),
        }
    }
}

/// The name tokio gives its threads, the few that [`blocking`] uses too.
const SERVES: &str = "tokio-rt-worker";

/// In a debug build, so in every test: a wait for `whom`, who may hang, is not on one of the threads that serve
/// everybody ([`apart`]).
///
/// # Panics
/// It is on one.
#[inline]
pub fn may_wait_for(whom: &str) {
    debug_assert_ne!(
        std::thread::current().name(),
        Some(SERVES),
        "a wait for {whom} on a thread that serves everybody: run it with doze_os::task::apart"
    );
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
    async fn work_apart_starts_at_once_and_its_panic_is_told() {
        let (tx, rx) = mpsc::channel();
        drop(apart("look", move || tx.send(7)));
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok(7));
        assert_eq!(apart("look", || 3).await, Ok(3));
        let lost = apart("look", || panic!("gone")).await;
        assert_eq!(lost, Err::<(), _>("the look broke off".to_owned()));
    }

    #[tokio::test]
    async fn a_wait_for_another_program_is_refused_where_everybody_is_served() {
        blocking(|| may_wait_for("the engine")).await.unwrap_err();
        apart("look", || may_wait_for("the engine")).await.unwrap();
    }

    #[tokio::test]
    async fn a_spawned_task_can_be_aborted() {
        let task = spawn(std::future::pending());
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
    }
}
