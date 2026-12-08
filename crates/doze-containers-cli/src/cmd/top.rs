//! `top`: the live view, one call into `doze-containers-tui`. It takes the whole terminal and reads keys, so
//! without one (a pipe, `-o json`, `-q`) it refuses and names `status -w`. Opening it wakes nothing: the engine is
//! asked for stored state and its two push streams; an engine that is not there is said as every command says it.

use super::Run;
use crate::out::{Done, Outcome, View};
use crate::place::{Conn, Place};
use doze_containers_view::problem;

pub(crate) fn run(x: &mut Run<'_, '_>) -> Outcome {
    if !(x.io.term.stdin && x.io.term.stdout) || x.mode.v2 || x.mode.quiet {
        return Err(problem::top_needs_terminal(x.inv));
    }
    let place = Place::of(x.io);
    // No engine is a refusal in the CLI's voice, before the screen is taken.
    drop(Conn::open(x, &place)?);
    let options = doze_containers_tui::Options {
        socket: place.socket(),
        log: place.log.clone(),
        inv: *x.inv,
        version: x.io.version.to_owned(),
        color: x.mode.color_out,
        zone: x.io.host.utc_offset(),
    };
    doze_containers_tui::run(&options)
        .map_err(|e| problem::top_terminal_failed(&e.to_string(), x.inv))?;
    Ok(Done {
        view: View::Streamed,
        problem: None,
    })
}
