//! One pull, as the daemon waits for it. How long an image takes is the line's to say, so a pull has no limit: it is over
//! when the engine says so, and the engine itself ends one whose registry sends nothing for a minute, three times in a row.
//! What is left to look at here is whether there is still an engine: one large layer is a stream that says nothing for
//! half an hour, and so is an engine that hangs. So while nothing is said the engine is greeted now and then.

use super::image;
use super::request::Want;
use doze_containers_client::Client;
use doze_containers_proto::control::{Event, EventKind, Op, Platform, PullProgress};
use doze_containers_view::pull::Pull;
use std::path::Path;
use std::time::{Duration, Instant};

/// How a pull that says nothing is watched.
#[derive(Debug, Clone, Copy)]
pub(super) struct Watch {
    /// How often the engine is greeted.
    pub(super) every: Duration,
    /// How long it may take to greet back.
    pub(super) within: Duration,
    /// How long it may greet nobody back before the pull is given up.
    pub(super) stuck: Duration,
}

const WATCH: Watch = Watch {
    every: Duration::from_secs(60),
    within: Duration::from_secs(10),
    stuck: Duration::from_secs(300),
};

/// Pulls the image of `want`, for its platform, in the engine at `socket`, over `c`; `says` is told how far it is, each
/// time that is something else.
///
/// # Errors
/// The engine's own, that there is none any more, or that the image is not for the platform.
///
/// It answers which platform the image is for.
pub(super) fn pull(
    c: &mut Client,
    socket: &Path,
    want: &Want,
    says: impl FnMut(String),
) -> Result<Platform, String> {
    watched(c, socket, want, (WATCH, says))
}

/// [`pull`], watched so.
pub(super) fn watched(
    c: &mut Client,
    socket: &Path,
    want: &Want,
    (watch, mut says): (Watch, impl FnMut(String)),
) -> Result<Platform, String> {
    let name = want.image.as_str();
    let at = socket.to_owned();
    let mut answered = Instant::now();
    c.ask_while_waiting(watch.every, move || {
        if super::engine::connect_within(&at, watch.within).is_ok() {
            answered = Instant::now();
        }
        match answered.elapsed() {
            silent if silent < watch.stuck => Ok(()),
            silent => Err(format!(
                "the containers engine has not answered for {}",
                doze_engine::spoken::duration(Duration::from_secs(silent.as_secs()))
            )),
        }
    });
    let mut so_far = Pull::of(name);
    let mut last = so_far.line();
    says(last.clone());
    let mut came = None;
    let each = |e: Event| {
        if let EventKind::Pull(step) = &e.kind {
            so_far.apply(step);
            // As doze.hcl has it, whatever the engine calls it.
            so_far.reference = Some(name.to_owned());
            match step {
                PullProgress::Ready(i) => came = Some(i.platform.clone()),
                // The engine counts more often than the line has something new to say.
                _ => {
                    let line = so_far.line();
                    if line != last {
                        last.clone_from(&line);
                        says(line);
                    }
                }
            }
        }
        true
    };
    let op = Op::ImagePull {
        reference: name.to_owned(),
        platform: want.request.platform.clone(),
    };
    c.stream(op, each).map_err(|f| image::refused(name, &f))?;
    match came {
        Some(p) if image::fits(want, &p) => Ok(p),
        Some(p) => Err(image::another(want, &p)),
        None => Err(format!("pulling {name} ended without the image")),
    }
}

#[cfg(test)]
#[path = "pull_tests.rs"]
mod tests;
