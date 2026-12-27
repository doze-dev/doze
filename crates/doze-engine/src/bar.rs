//! Why an instance may not start now: something only the engine's host knows (its data is half deleted, say), or a process
//! that a stopped daemon may have left on its data. The one place every start goes through, whatever its kind and whatever
//! asked for it.

use crate::engine::Engine;
use crate::stack::Stack;
use std::sync::{Arc, OnceLock};

/// Of an instance of the stack, by name: why nothing of it may start (`None`: it may). Asked at each start, on an async
/// thread, so it may read a small file and no more.
pub type Bar = Arc<dyn Fn(&Stack, &str) -> Option<String> + Send + Sync>;

/// The hook, once set.
#[derive(Default)]
pub(crate) struct Hook(OnceLock<Bar>);

impl std::fmt::Debug for Hook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.get().is_some() {
            "Hook(set)"
        } else {
            "Hook(none)"
        })
    }
}

impl Engine {
    /// Asks `f` before each start from now on (once; a second call changes nothing). A start it bars is failed with what it
    /// says, never counted as a failure in a row.
    pub fn bar_starts_with(&self, f: Bar) {
        let _ = self.inner.bar.0.set(f);
    }

    pub(crate) fn barred(&self, name: &str) -> Option<String> {
        let stack = self.stack();
        // Looked at for each start: the way out is to delete the record, and the daemon goes on.
        crate::leftovers::unknown(&stack.run_dir(), name)
            .or_else(|| self.inner.bar.0.get()?(&stack, name))
    }
}
