//! Work that may wait for a disk, a socket or a program, off the thread that draws and on a thread of its own: GPUI's
//! background threads are few on Linux, and a handful of long `doze up`s, or one project on a dead disk, would use them
//! up for everything else.

use std::sync::{Arc, Mutex, PoisonError};

use gpui::{BackgroundExecutor, Task};

/// Runs work on a thread of its own.
pub(crate) trait Aside {
    /// `work`, on a thread of its own; the task ends with what it gives. Work that never ends holds up nobody but who
    /// waits for the task.
    fn aside<R: Send + 'static>(&self, work: impl FnOnce() -> R + Send + 'static) -> Task<R>;
}

impl Aside for BackgroundExecutor {
    #[allow(
        clippy::disallowed_methods,
        reason = "held to put the answer in, no longer"
    )]
    fn aside<R: Send + 'static>(&self, work: impl FnOnce() -> R + Send + 'static) -> Task<R> {
        // The caller's part is no more than this: all else is there once, whatever the work and its answer are.
        let answer = Arc::new(Mutex::new(None));
        let put = answer.clone();
        let work: Work = Box::new(move || {
            let r = work();
            *put.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
        });
        // GPUI's test clock runs its own threads' work in turn; a real thread's end it does not wait for.
        let done = if cfg!(any(test, feature = "capture")) && !for_real() {
            Done::later(work)
        } else {
            on_a_thread(work)
        };
        self.spawn(given(answer, done))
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

/// Work whose answer goes where its caller put a place for it.
type Work = Box<dyn FnOnce() + Send>;

/// Work under way: `over` says when it is done, `left` holds work no thread has taken.
struct Done {
    over: async_channel::Receiver<()>,
    left: async_channel::Receiver<Work>,
}

impl Done {
    /// `work`, to be done by whoever waits for it.
    fn later(work: Work) -> Done {
        let (give, left) = async_channel::bounded(1);
        let _ = give.try_send(work);
        let (_, over) = async_channel::bounded(1);
        Done { over, left }
    }

    /// Ends when the work has.
    async fn wait(self) {
        match self.left.try_recv() {
            Ok(work) => slow(work),
            Err(_) => {
                let _ = self.over.recv().await;
            }
        }
    }
}

/// Does the work, which the thread that draws never may.
fn slow(work: Work) {
    doze_desk::drawing::not_here("slow work is done");
    work();
}

/// `work` on a new thread; with none to be had, on the one that waits for it.
fn on_a_thread(work: Work) -> Done {
    let (tx, over) = async_channel::bounded(1);
    let (hand, theirs) = std::sync::mpsc::channel::<Work>();
    let started = std::thread::Builder::new()
        .name("doze-app aside".into())
        .spawn(move || {
            if let Ok(work) = theirs.recv() {
                slow(work);
                let _ = tx.send_blocking(());
            }
        });
    match started {
        Ok(_) => {
            let _ = hand.send(work);
            let (_, left) = async_channel::bounded(1);
            Done { over, left }
        }
        Err(_) => Done::later(work),
    }
}

/// What the work put in its place once it is done.
#[allow(
    clippy::disallowed_methods,
    reason = "the work is done: nobody else has it"
)]
async fn given<R>(answer: Arc<Mutex<Option<R>>>, done: Done) -> R {
    done.wait().await;
    let r = answer.lock().unwrap_or_else(PoisonError::into_inner).take();
    match r {
        Some(r) => r,
        // The work panicked, which the log says: there is no answer to give.
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::{Done, given, on_a_thread};
    use std::pin::pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    #[test]
    fn work_that_never_ends_leaves_other_work_its_threads() {
        let (_hold, never) = async_channel::bounded::<()>(1);
        // More than any machine has background threads.
        let stuck: Vec<_> = (0..64)
            .map(|_| {
                let never = never.clone();
                on_a_thread(Box::new(move || {
                    let _ = never.recv_blocking();
                }))
            })
            .collect();
        let (tx, rx) = std::sync::mpsc::channel();
        let _other = on_a_thread(Box::new(move || {
            let _ = tx.send(std::thread::current().id());
        }));
        let at = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_ne!(at, std::thread::current().id());
        drop(stuck);
    }

    #[test]
    fn the_answer_comes_from_the_thread_or_from_who_waits() {
        for start in [on_a_thread, Done::later] {
            let answer = Arc::new(Mutex::new(None));
            let put = answer.clone();
            let done = start(Box::new(move || *put.lock().unwrap() = Some(7)));
            let (mut given, mut cx) = (
                pin!(given(answer, done)),
                Context::from_waker(Waker::noop()),
            );
            let begun = std::time::Instant::now();
            while given.as_mut().poll(&mut cx) != Poll::Ready(7) {
                assert!(begun.elapsed().as_secs() < 10, "no answer came");
                std::thread::yield_now();
            }
        }
    }
}
