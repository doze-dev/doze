//! What a start reads of an `env_file`. A password manager can offer one as a named pipe: whoever opens it is asked whether
//! that may be, and then gets the variables, once. So it is read by a start and by nothing else, as often as there are
//! starts, and a start waits for it as long as it does for a command of its own, and can be ended meanwhile.
//!
//! The values are secrets: no text says a line of it.

use crate::engine::Engine;
use std::collections::BTreeMap;
use std::io::{self, Read as _};
use std::path::Path;
use std::time::Duration;

/// How often a pipe is looked at.
const LOOK: Duration = Duration::from_millis(50);
/// When it is said that it is waited for.
const SAID_AFTER: Duration = Duration::from_secs(3);
/// The most an `env_file` may be: whatever writes more writes something else.
const MOST: usize = 4 << 20;

/// The variables of the `env_file` at `path`, for a start of `name`. `Ok(None)`: it is not there.
///
/// It can be dropped at any moment: nothing goes on reading.
pub(crate) async fn read(
    e: &Engine,
    name: &str,
    path: &Path,
) -> Result<Option<BTreeMap<String, String>>, String> {
    let not_read = |why: String| format!("env_file {} cannot be read: {why}", path.display());
    match std::fs::metadata(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(not_read(err.to_string())),
        Ok(m) if m.is_file() => {
            let text = std::fs::read_to_string(path).map_err(|err| not_read(err.to_string()))?;
            return Ok(Some(doze_os::dotenv::parse(&text)));
        }
        Ok(_) => {}
    }
    let pipe = doze_os::fs::open_pipe(path).map_err(|err| not_read(err.to_string()))?;
    let waits = format!(
        "waiting for somebody to write to its env_file {}, which is a named pipe",
        path.display()
    );
    let come = piped(pipe);
    tokio::pin!(come);
    let limit = crate::steps::STEP_LIMIT;
    let said = async {
        tokio::time::sleep(SAID_AFTER).await;
        let _at = e.at(name, waits);
        tokio::time::sleep(limit).await;
    };
    let text = tokio::select! {
        text = &mut come => text.map_err(|err| not_read(err.to_string()))?,
        () = said => return Err(not_read(format!(
            "it is a named pipe, and nobody wrote all of it within {}",
            crate::spoken::duration(limit)
        ))),
    };
    Ok(Some(doze_os::dotenv::parse(&text)))
}

/// All that is written to `pipe`, which does not wait by itself, until its last writer closed it.
async fn piped(mut pipe: std::fs::File) -> io::Result<String> {
    let mut all = Vec::new();
    let mut some = [0; 4096];
    let mut written_to = false;
    loop {
        match pipe.read(&mut some) {
            // Nobody has it open: not yet, or not any more.
            Ok(0) if written_to => break,
            Ok(0) => tokio::time::sleep(LOOK).await,
            Ok(n) => {
                written_to = true;
                all.extend_from_slice(some.get(..n).unwrap_or_default());
                if all.len() > MOST {
                    return Err(io::Error::other(
                        "more is written to it than variables take",
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                written_to = true;
                tokio::time::sleep(LOOK).await;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    // Its own words would quote what they stand beside.
    String::from_utf8(all).map_err(|_| io::Error::other("what is written to it is not text"))
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
#[path = "env_at_start_tests.rs"]
mod tests;
