//! The files and folders of this machine that a block mounts, looked at before its container is made or started.
//!
//! The containers engine makes a missing one a folder, as Docker's `-v` does. Of a settings file that somebody forgot, that
//! leaves a folder of that name in the project: the file cannot be put there any more, and nothing says what happened. So a
//! block does not start without what it mounts, unless it says `create = true`: then doze makes the folder. It is looked
//! at when the block starts, after what it needs: a task may be what makes it.

use super::request::Want;
use doze_runspec::Mount;
use std::path::Path;

/// Why `want` cannot start: it mounts what is not there. A folder that it says to make is there after this.
///
/// # Errors
/// What is missing and what to do, or why the folder cannot be made.
pub(super) fn there(want: &Want) -> Result<(), String> {
    for mount in &want.request.mounts {
        let Mount::Bind { source, target, .. } = mount else {
            continue;
        };
        let at = Path::new(source);
        // One that cannot be looked at may be there: the engine says what is wrong with it. An engine's socket is the
        // engine's own to give.
        if !matches!(at.try_exists(), Ok(false)) || source.ends_with(".sock") {
            continue;
        }
        let shown = doze_os::fs::shown(at);
        if !want.creates.contains(source) {
            return Err(format!(
                "{shown} is not there, and {} mounts it at {target}. Put the file or folder there, then `doze up {}`. If \
                 it is a folder that may start empty, write `create = true` in that mount",
                want.block, want.block
            ));
        }
        std::fs::create_dir_all(at)
            .map_err(|e| format!("the folder {shown}, mounted at {target}, cannot be made: {e}"))?;
    }
    Ok(())
}

/// What the engine says when a file is mounted where the container has a folder, or the other way round.
#[cfg(unix)]
const CHANGED: &str = "make the container again if that changed";

/// `why` the container `name` did not start, with how it is made again when that is what it takes.
#[cfg(unix)]
pub(super) fn how_again(why: String, name: &str) -> String {
    if !why.contains(CHANGED) {
        return why;
    }
    format!(
        "{why}: `doze containers rm {name}`, then start it again. What it keeps in volumes stays; what it wrote anywhere else goes"
    )
}

#[cfg(all(test, unix))]
#[path = "mounted_tests.rs"]
mod tests;
