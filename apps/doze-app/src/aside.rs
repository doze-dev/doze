//! Work that may wait for a disk, a socket or a program, off the thread that draws and on a thread of its own: GPUI's
//! background threads are few on Linux, and a handful of long `doze up`s, or one project on a dead disk, would use them
//! up for everything else.

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use gpui::{BackgroundExecutor, Task};

/// Runs work on a thread of its own.
pub(crate) trait Aside {
    /// `work`, on a thread of its own; the task ends with what it gives. Work that never ends holds up nobody but who
    /// waits for the task.
    fn aside<R: Send + 'static>(&self, work: impl FnOnce() -> R + Send + 'static) -> Task<R>;

    /// The same, waited for no longer than `limit`: `None` then, while the work goes on.
    fn aside_within<R: Send + 'static>(
        &self,
        limit: Duration,
        work: impl FnOnce() -> R + Send + 'static,
    ) -> Task<Option<R>>;
}

impl Aside for BackgroundExecutor {
    fn aside<R: Send + 'static>(&self, work: impl FnOnce() -> R + Send + 'static) -> Task<R> {
        let work = move || {
            doze_desk::drawing::not_here("slow work is done");
            work()
        };
        // GPUI's test clock runs its own threads' work in turn; a real thread's end it does not wait for.
        if cfg!(any(test, feature = "capture")) && !for_real() {
            return self.spawn(async move { work() });
        }
        let done = on_a_thread(work);
        self.spawn(done)
    }

    fn aside_within<R: Send + 'static>(
        &self,
        limit: Duration,
        work: impl FnOnce() -> R + Send + 'static,
    ) -> Task<Option<R>> {
        let (work, over) = (self.aside(work), self.timer(limit));
        self.spawn(first(work, over))
    }
}

/// Whether a test asked for real threads (`for_real_here`): for work that ends only when the test ends it.
fn for_real() -> bool {
    #[cfg(test)]
    return FOR_REAL.get();
    #[cfg(not(test))]
    false
}

#[cfg(test)]
thread_local! {
    static FOR_REAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// From here on this test's work runs on threads of its own, as the app's does.
#[cfg(all(test, feature = "capture", unix))]
pub(crate) fn for_real_here() {
    FOR_REAL.set(true);
}

/// `work` on a new thread; with none to be had, on the one that waits for it.
fn on_a_thread<R: Send + 'static>(
    work: impl FnOnce() -> R + Send + 'static,
) -> impl Future<Output = R> + Send {
    let (tx, rx) = async_channel::bounded(1);
    let (give, take) = async_channel::bounded(1);
    let _ = give.try_send(work);
    let theirs = take.clone();
    let started = std::thread::Builder::new()
        .name("doze-app aside".into())
        .spawn(move || {
            if let Ok(work) = theirs.recv_blocking() {
                let _ = tx.send_blocking(work());
            }
        })
        .is_ok();
    async move {
        if !started && let Ok(work) = take.try_recv() {
            return work();
        }
        match rx.recv().await {
            Ok(r) => r,
            // The work panicked, which the log says: there is no answer to give.
            Err(_) => std::future::pending().await,
        }
    }
}

/// What `work` gives, or `None` when `over` ends first.
async fn first<R>(work: impl Future<Output = R>, over: impl Future<Output = ()>) -> Option<R> {
    let (mut work, mut over) = (pin!(work), pin!(over));
    poll_fn(|cx| {
        if let Poll::Ready(r) = work.as_mut().poll(cx) {
            return Poll::Ready(Some(r));
        }
        over.as_mut().poll(cx).map(|()| None)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::{first, on_a_thread};
    use std::future::{pending, ready};
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    #[test]
    fn work_that_never_ends_leaves_other_work_its_threads() {
        let (_hold, never) = async_channel::bounded::<()>(1);
        // More than any machine has background threads.
        let stuck: Vec<_> = (0..64)
            .map(|_| {
                let never = never.clone();
                on_a_thread(move || never.recv_blocking().is_ok())
            })
            .collect();
        let (tx, rx) = std::sync::mpsc::channel();
        let _other = on_a_thread(move || tx.send(std::thread::current().id()));
        let at = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_ne!(at, std::thread::current().id());
        drop(stuck);
    }

    #[test]
    fn a_limit_ends_the_wait() {
        let mut cx = Context::from_waker(Waker::noop());
        let over = pin!(first(pending::<u8>(), ready(())));
        assert_eq!(over.poll(&mut cx), Poll::Ready(None));
        let done = pin!(first(ready(7), ready(())));
        assert_eq!(done.poll(&mut cx), Poll::Ready(Some(7)));
    }
}
