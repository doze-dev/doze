//! A client program run in its container (`crate::client`): the names it may have are looked for there one by one, by a
//! command of its own each, since the one that gets the person's input must be the one that reads it.

use super::Run;
use super::stream::{answers, begin, carry_to_end, terminal_of};
use crate::client::{ClientInside, ClientRan};
use crate::place::{self, Place};
use doze_containers_client::control::Exec;
use doze_containers_view::problem::Problem;
use doze_containers_view::{shell, verbs};
use std::io::Read;

pub(crate) fn client_inside(
    x: &mut Run<'_, '_>,
    what: &ClientInside<'_>,
    found: &mut dyn FnMut(&mut crate::Io<'_>, &str),
) -> Result<ClientRan, Problem> {
    let place = place::of(x.io);
    let mut there = None;
    for program in what.programs {
        if has(x, &place, what.container, program)? {
            there = Some(*program);
            break;
        }
    }
    let Some(program) = there else {
        return Ok(ClientRan::NoClient);
    };
    found(x.io, program);
    let tty = x.io.term.stdin && x.io.term.stdout;
    let mut env: Vec<String> = what.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
    env.extend(terminal_of(x, tty, &env));
    let mut argv = vec![program.to_owned()];
    argv.extend(what.args.iter().cloned());
    let opened = begin(x, &place, what.container, |container| Exec {
        container,
        argv,
        env,
        user: None,
        working_dir: None,
        tty,
    })?;
    let how = super::carry::How {
        tty,
        stdin: true,
        reads: false,
        answers: Some(answers(x, &place, opened.1.clone())),
        since: None,
    };
    let code = carry_to_end(x, &place, (opened, what.container), how)?;
    Ok(ClientRan::Exited(code))
}

/// Whether the container has `program`: it is asked its version. What it prints comes in frames; what the engine says in
/// place of it, when it could not be run at all, does not.
fn has(
    x: &mut Run<'_, '_>,
    place: &Place,
    container: &str,
    program: &str,
) -> Result<bool, Problem> {
    let (conn, ticket) = begin(x, place, container, |container| Exec {
        container,
        argv: vec![program.to_owned(), "--version".into()],
        env: Vec::new(),
        user: None,
        working_dir: None,
        tty: false,
    })?;
    let failed = |e: std::io::Error| verbs::stream_failed(&e.to_string());
    let mut stream = conn.0.open(&ticket).map_err(failed)?;
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut said = Vec::new();
    // A program that takes this for no question may print for ever: its first words are enough.
    let mut first = (&mut stream).take(64 << 10);
    first.read_to_end(&mut said).map_err(failed)?;
    // Said by the engine itself, or by the container's small init as the command's own output.
    let text = String::from_utf8_lossy(&said);
    if shell::is_missing(&text) {
        return Ok(false);
    }
    match said.first() {
        Some(b) if *b > 2 => Err(super::stream::not_started(&text, 126)),
        _ => Ok(true),
    }
}
