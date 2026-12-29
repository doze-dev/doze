//! `top`: the live view, one call into `doze-containers-tui`. It takes the whole terminal and reads keys, so
//! without one (a pipe, `-o json`, `-q`) it refuses and names `status -w`. Opening it wakes nothing: the engine is
//! asked for stored state and its two push streams; an engine that is not there is said as every command says it.

use super::Run;
use crate::StackRefused;
use crate::out::{Done, Outcome, View};
use crate::place::{self, Conn, Place};
use doze_containers_client::Client;
use doze_containers_tui::Stacks;
use doze_containers_view::problem;
use std::time::{Duration, Instant};

/// The view's way to a doze stack's daemon, and the words for when there is none to be had.
fn stacks(x: &Run<'_, '_>) -> Stacks {
    let tell = super::teller(x);
    let (ask, inv) = (x.io.host.stack_asker(), *x.inv);
    let ask = std::sync::Arc::new(move |r: &doze_containers_view::stack::Routed| {
        ask(&r.stack, &r.block, r.verb).map_err(|refused| match refused {
            StackRefused::Down => r.down_said(),
            StackRefused::Unreached => format!("{}: {}", r.unreached(&inv).message, r.cmd()),
            StackRefused::Said(p) => p.message,
        })
    });
    Stacks { ask, tell }
}

/// How long an engine has to say hello before the view opens without it, and says itself for how long none has answered.
const HELLO: Duration = Duration::from_secs(2);

/// Whether there is no engine to be had: said at once, unlike one that is stopped or stuck, which says nothing.
fn refuses(x: &Run<'_, '_>, place: &Place) -> bool {
    let from = Instant::now();
    let greeted = Client::greeted_within(&place.socket(), "cli", x.io.version, HELLO);
    greeted.is_err() && from.elapsed() < HELLO
}

pub(crate) fn run(x: &mut Run<'_, '_>) -> Outcome {
    if !(x.io.term.stdin && x.io.term.stdout) || x.mode.v2 || x.mode.quiet {
        return Err(problem::top_needs_terminal(x.inv));
    }
    let place = place::of(x.io);
    if refuses(x, &place) {
        // No engine is a refusal in the CLI's voice, before the screen is taken.
        drop(Conn::open(x, &place)?);
    }
    let options = doze_containers_tui::Options {
        socket: place.socket(),
        log: place.log.clone(),
        inv: *x.inv,
        version: x.io.version.to_owned(),
        color: x.mode.color_out,
        zone: x.io.host.utc_offset(),
        stacks: stacks(x),
    };
    doze_containers_tui::run(&options)
        .map_err(|e| problem::top_terminal_failed(&e.to_string(), x.inv))?;
    Ok(Done {
        view: View::Streamed,
        problem: None,
    })
}
