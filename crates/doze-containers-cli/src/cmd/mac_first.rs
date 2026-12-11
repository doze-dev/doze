//! The first `dzc` on a Mac (storyboard cli-01): no init step. A program that carries an engine set (Homebrew's
//! `libexec/doze-containers`, the tarball) and finds no engine for its home sets the per-user launchd job up
//! itself, as `dzc install` would, and says so once: `✓ set up for you · the engine starts when something
//! connects and leaves when idle`. Nothing is asked and no password is needed: the job is the person's own.
//!
//! It is not done when the engine is someone else's to set up: `doze containers` (Doze.app installs the engine at
//! its start), a run directory named by `DOZE_CONTAINERS_RUN` (an engine started elsewhere), a program with no set
//! beside it (a build from source), an engine already installed for this home (`install` and the repair before
//! each command look after it), a job file already there, an engine already answering, or an engine uninstalled on
//! purpose (the note in its install record).

use super::Run;
use super::engine_set::State;
use super::mac::{self, Mac};
use crate::args::InstallEngine;
use crate::place::Place;
use doze_containers_client::launchd::agent_file;
use std::path::Path;

/// Sets the engine up if this is the first run that should; the line to say when it did, or why it could not.
pub(crate) fn first_run(x: &Run<'_, '_>) -> Option<Result<(), String>> {
    if !x.inv.standalone() || x.io.var("DOZE_CONTAINERS_RUN").is_some() {
        return None;
    }
    let engines = super::engine_set::engines(&x.io.home);
    // Uninstalled on purpose (its note in the record): only `dzc install` puts it back.
    let state = State::read(&engines);
    if state.in_use.is_some() || state.uninstalled.is_some() {
        return None;
    }
    let m = Mac::of(x).ok()?;
    let job = m.job(Path::new("/"));
    if agent_file(&m.user_home, &job.label).exists() || answers(&Place::of(x.io).socket()) {
        return None;
    }
    let ask = InstallEngine {
        dry_run: false,
        from: None,
        previous: false,
    };
    // A program with no set beside it has nothing to set up: its commands say what to do, as before.
    let own = mac::own_set(x, &ask).ok()?;
    Some(set_up(x, &m, &own).map_err(|p| p.message))
}

fn set_up(
    x: &Run<'_, '_>,
    m: &Mac,
    own: &super::engine_set::Set,
) -> Result<(), doze_containers_view::Problem> {
    let _held = mac::lock(&m.engines)?;
    let mut state = State::read(&m.engines);
    mac::put(x, m, own, None, &mut state)?;
    state.door(x.inv.program(), &own.dir);
    state.write(&m.engines).map_err(|why| mac::machine(&why))
}

fn answers(socket: &Path) -> bool {
    std::os::unix::net::UnixStream::connect(socket).is_ok()
}
