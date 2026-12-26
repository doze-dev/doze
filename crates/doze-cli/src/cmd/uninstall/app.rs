//! The Doze app while it runs: whether it does, and asking it to quit. It is never killed.

use crate::ctx::Ctx;
use doze_projects::app;
use std::path::Path;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(100);

/// Whether an app holds this doze home.
pub(crate) fn open(home: &Path) -> bool {
    let lock = app::lock(home);
    // Looked for first: taking a lock makes its file.
    lock.is_file() && matches!(doze_os::fs::try_lock(&lock), Ok(None))
}

/// Asks the app to quit, as ⌘Q does, and waits until it has; false when it is still open.
pub(crate) fn quit(ctx: &Ctx<'_>) -> bool {
    if cfg!(target_os = "macos") {
        let ask = format!(
            "tell application id \"{}\" to quit",
            doze_os::autostart::LABEL
        );
        let _ = ctx
            .host
            .output(Path::new("/usr/bin/osascript"), &["-e".to_owned(), ask]);
    }
    // It asks its own questions first, when something is under way.
    let limit = ctx.host.settle() * 5;
    let start = Instant::now();
    while open(&ctx.home) {
        if start.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(POLL);
    }
    true
}
