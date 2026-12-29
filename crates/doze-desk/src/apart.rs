//! Threads of the app's own, for work that may wait for a disk, a socket or a program, and the locks that such a thread
//! shares with the one that draws.

use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Runs `work` on a thread of its own, which nobody waits for. Whether there was one to be had: when not, `work` is
/// dropped, and what was marked as under way is not.
#[must_use]
pub(crate) fn start(name: &str, work: impl FnOnce() + Send + 'static) -> bool {
    #[cfg(test)]
    if tests::NONE.get() {
        return false;
    }
    let made = std::thread::Builder::new().name(name.into()).spawn(work);
    made.is_ok()
}

/// Locks what the drawing thread locks too, also when a thread panicked with it: each value here is whole on its own.
/// Whoever has it only copies in and out. In a debug build, slow work that is begun while it is held panics
/// ([`crate::drawing::not_here`]), as the window would wait for that work.
#[allow(clippy::disallowed_methods, reason = "the one that is looked after")]
pub(crate) fn lock<T>(m: &Mutex<T>) -> Held<'_, T> {
    let guard = m.lock().unwrap_or_else(PoisonError::into_inner);
    #[cfg(debug_assertions)]
    crate::drawing::holds(1);
    Held(guard)
}

/// What [`lock`] gives, until it is dropped.
#[derive(Debug)]
pub(crate) struct Held<'a, T>(MutexGuard<'a, T>);

impl<T> Deref for Held<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Held<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

#[cfg(debug_assertions)]
impl<T> Drop for Held<'_, T> {
    fn drop(&mut self) {
        crate::drawing::holds(-1);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
        /// This test's thread gets no other one.
        pub(crate) static NONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    #[test]
    #[should_panic(
        expected = "a file is read while a lock is held that the thread that draws takes"
    )]
    fn no_slow_work_is_begun_with_a_lock_of_the_window() {
        let m = Mutex::new(0);
        *lock(&m) += 1;
        crate::drawing::not_here("a file is read");
        let _held = lock(&m);
        crate::drawing::not_here("a file is read");
    }
}
