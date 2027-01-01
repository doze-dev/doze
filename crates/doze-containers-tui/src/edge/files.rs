//! Files at the edge. A container's: `container.files` and `container.read`, each on a connection and a thread
//! of its own (the engine reads a disk), and a whole file saved to the folder the program was started in. Nothing
//! is asked with `wake`: a sleeping engine refuses, and the model offers the wake. And this machine's: the file a
//! Compose project was brought up from, read from the disk for its screen.

use super::engine::Reach;
use crate::files::Refusal;
use crate::msg::{Cmd, Msg};
use doze_containers_client::Fault;
use doze_containers_client::control::FileChunk;
use doze_containers_client::files::{NotSaved, READ_MOST, asleep, save, unknown_op};
use doze_containers_view::files::{self as said, PREVIEW_MOST, base, text_of};
use doze_containers_view::format::tilde;
use doze_containers_view::top::files as words;
use std::io::Read as _;
use std::path::Path;

/// A fault of a listing or a read, as the model tells them apart.
fn refusal(f: &Fault) -> Refusal {
    if asleep(f) {
        Refusal::Asleep
    } else if unknown_op(f) {
        Refusal::TooOld
    } else {
        Refusal::Said(f.message.clone())
    }
}

/// A connection that could not be made, as a fault: said like any other refusal.
fn unreachable(why: String) -> Fault {
    Fault::new(doze_containers_client::ErrorCode::Internal, why)
}

/// Lists the folder `path` of container `id`.
pub(super) fn list(reach: &Reach, id: String, path: String) {
    let reach = reach.clone();
    std::thread::spawn(move || {
        let answer = reach
            .connect()
            .map_err(unreachable)
            .and_then(|mut c| c.files(&id, &path, false))
            .map_err(|f| refusal(&f));
        let _ = reach.tx.send(Msg::Listed { id, path, answer });
    });
}

/// Reads the start of the file `path` of container `id`, for a preview.
pub(super) fn preview(reach: &Reach, id: String, path: String) {
    let reach = reach.clone();
    std::thread::spawn(move || {
        let read = reach
            .connect()
            .map_err(unreachable)
            .and_then(|mut c| c.read(&id, &path, (0, PREVIEW_MOST), false));
        let size = read.as_ref().ok().map(|chunk| chunk.size);
        let answer = read.map(text_of).map_err(|f| refusal(&f));
        let _ = reach.tx.send(Msg::Previewed {
            id,
            path,
            size,
            answer,
        });
    });
}

/// Saves the file `path` of the container called `name`, whose pieces `read` gives, into `dir`; what to say of it.
/// A sleeping engine is not woken for it: the refusal says how to wake it.
pub(super) fn save_into(
    dir: &Path,
    (name, path): (&str, &str),
    read: impl FnMut(u64) -> Result<FileChunk, Fault>,
) -> Msg {
    let wanted = base(path);
    match save(dir, wanted, read) {
        Ok(saved) => {
            let home = std::env::var("HOME").ok();
            let dir = tilde(&dir.display().to_string(), home.as_deref());
            Msg::Said(words::saved(wanted, &saved.name, &dir, saved.size))
        }
        Err(NotSaved::Engine(f)) if asleep(&f) => Msg::Refused(said::asleep(name).0),
        Err(NotSaved::Engine(f)) => Msg::Refused(words::refused(path, &f.message).1),
        Err(NotSaved::Changed) => Msg::Refused(said::CHANGED.to_owned()),
        Err(NotSaved::Disk(why)) => Msg::Refused(format!("{wanted} could not be saved: {why}")),
    }
}

/// Saves the file `path` of container `id` into the folder the program was started in, piece by piece on one
/// connection.
pub(super) fn save_file(reach: &Reach, cmd: &Cmd) {
    let Cmd::SaveFile { id, name, path } = cmd else {
        return;
    };
    let said = match (std::env::current_dir(), reach.connect()) {
        (Err(e), _) => Msg::Refused(format!("the current folder could not be found: {e}")),
        (_, Err(why)) => Msg::Refused(why),
        (Ok(dir), Ok(mut c)) => save_into(&dir, (name, path), |at| {
            c.read(id, path, (at, READ_MOST), false)
        }),
    };
    let _ = reach.tx.send(said);
    let _ = reach.tx.send(Msg::Done(Box::new(cmd.clone())));
}

/// The text of the file `path` of this machine, as a group's screen shows it: all of it up to
/// [`doze_containers_view::top::stack::FILE_MOST`], bytes that are not text shown as such.
pub(super) fn host_text(path: &Path) -> Result<String, String> {
    use doze_containers_view::top::stack::{FILE_MOST, too_big};
    let of = std::fs::metadata(path).map_err(|e| e.to_string())?;
    // A container's label names the path: a device or a pipe there would have no size, and no end.
    if !of.is_file() {
        return Err("it is not a file".to_owned());
    }
    if of.len() > FILE_MOST {
        return Err(too_big(of.len()));
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(FILE_MOST)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Reads the file `path` of this machine for a group's screen, on a thread of its own (a disk may be slow).
pub(super) fn read_host(reach: &Reach, path: String) {
    let tx = reach.tx.clone();
    std::thread::spawn(move || {
        let answer = host_text(Path::new(&path));
        let _ = tx.send(Msg::FileRead { path, answer });
    });
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
