//! The Doze app while it runs: whether it does, and asking it to quit. It is never killed.

use super::daemons::same;
use crate::ctx::Ctx;
use doze_projects::app;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(100);

/// Whether an app holds this doze home.
pub(crate) fn open(home: &Path) -> bool {
    let lock = app::lock(home);
    // Looked for first: taking a lock makes its file.
    lock.is_file() && matches!(doze_os::fs::try_lock(&lock), Ok(None))
}

/// The app's lock, held so that none opens on this home meanwhile; `None` inside where there never was one, and where its
/// folder is a link: nothing is made in the folder that leads to.
///
/// # Errors
/// An app holds it, or it could not be taken.
pub(crate) fn hold(home: &Path) -> std::io::Result<Option<doze_os::fs::Lock>> {
    let lock = app::lock(home);
    let folder = lock.parent();
    let outside = !lock.exists() && folder.is_some_and(super::files::is_link);
    if outside || !folder.is_some_and(Path::is_dir) {
        return Ok(None);
    }
    match doze_os::fs::try_lock(&lock)? {
        Some(held) => Ok(Some(held)),
        None => Err(std::io::ErrorKind::WouldBlock.into()),
    }
}

/// Whether the one Doze app that runs is that of this doze home. macOS asks an app by its name alone, so with two of them
/// open, or one of another home, another's could be the one that quits.
fn alone(ctx: &Ctx<'_>) -> bool {
    let all = ctx.host.processes().unwrap_or_default();
    let mut apps = all.iter().filter(|p| {
        let mut args = p.args.iter();
        // Its program also serves as doze's daemon, under a word that no person types.
        args.next().is_some_and(|a| a.ends_with("/doze-app"))
            && !args.next().is_some_and(|a| a.starts_with("__"))
    });
    let (Some(app), None) = (apps.next(), apps.next()) else {
        return false;
    };
    let home = app.var(doze_os::home::HOME_ENV).map(PathBuf::from);
    home.or_else(|| ctx.host.person_home())
        .is_some_and(|home| same(&home, &ctx.home))
}

/// Asks the app of this doze home to quit, as ⌘Q does, and waits until it has; false when it is still open.
pub(crate) fn quit(ctx: &Ctx<'_>) -> bool {
    if cfg!(target_os = "macos") {
        if !alone(ctx) {
            return false;
        }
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
