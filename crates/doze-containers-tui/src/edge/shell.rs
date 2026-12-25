//! A shell in a container (storyboard tui-06): the live view steps aside, the terminal is handed to
//! `container.exec` with a terminal, and the view comes back when the shell ends. A sleeping container is woken by
//! the exec; the wait is named while it lasts, and said afterwards as the engine measured it.

use super::engine::Engine;
use super::now_ms;
use crate::model::Model;
use crate::msg::Msg;
use crate::update;
use doze_containers_client::control::{Answer, ContainerPhase, Exec, Op};
use doze_containers_client::{Client, StreamTicket};
use doze_containers_view::Container;
use doze_containers_view::logs::crumbs;
use doze_containers_view::stack::{StackVerb, route};
use doze_containers_view::{Line, Tone, shell as words, top};
use ratatui_crossterm::crossterm::terminal;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::io::{self, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::Receiver;

/// How long one wait for a key or output lasts before the window's size is looked at again.
const BOUND: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 250_000_000,
};
/// How much of the first output is kept, to tell an engine's refusal from a shell.
const FIRST: usize = 512;

fn sgr(tone: Tone) -> Option<&'static str> {
    match tone {
        Tone::Good => Some("32"),
        Tone::Warn => Some("33"),
        Tone::Bad => Some("1;31"),
        Tone::Bright => Some("1"),
        Tone::Dim => Some("2"),
        Tone::Cool => Some("36"),
        Tone::Text => None,
    }
}

/// Writes one line on the terminal as it is (raw mode: the line end is written whole).
fn say(color: bool, line: &Line) {
    let mut text = String::new();
    for span in &line.0 {
        match sgr(span.tone).filter(|_| color) {
            Some(code) => text.push_str(&format!("\x1b[{code}m{}\x1b[0m", span.text)),
            None => text.push_str(&span.text),
        }
    }
    let mut out = io::stdout();
    let _ = write!(out, "{text}\r\n");
    let _ = out.flush();
}

/// Takes in what the engine said while the loop was not looking, so the model is current.
fn catch_up(model: &mut Model, rx: &Receiver<Msg>) {
    while let Ok(msg) = rx.try_recv() {
        let (after, _) = update(model.clone(), msg, now_ms());
        *model = after;
    }
}

/// The wake the shell caused, as every surface says a wake: the one the view saw go by, else the one the engine
/// keeps on the container. The engine keeps it there before it answers the exec, while its event comes on the
/// view's other connection and may not have arrived yet; `before` is the wake the container had until now.
fn woke(client: &mut Client, model: &Model, c: &Container, before: Option<u64>) -> Option<Line> {
    let engine = model.engine.as_ref()?;
    if let Some(seen) = model
        .woke
        .as_ref()
        .filter(|w| w.container.as_deref() == Some(c.id.as_str()) && Some(w.wake.at_ms) != before)
    {
        return Some(top::woke_line(
            engine,
            &seen.wake,
            Some(c),
            &model.containers,
            &model.inv,
        ));
    }
    let Ok(Answer::Containers(all)) = client.call(Op::ContainerList) else {
        return None;
    };
    let all = Container::all(all);
    let now = all.iter().find(|n| n.id == c.id)?;
    let w = now.last_wake.as_ref().filter(|w| Some(w.at_ms) != before)?;
    Some(top::woke_line(engine, w, Some(now), &all, &model.inv))
}

/// Carries keys to the shell and its output to the terminal until the engine closes the stream. Gives the first
/// of the output back.
fn carry(client: &mut Client, ticket: &StreamTicket, stream: &UnixStream) -> Vec<u8> {
    let (stdin, mut out) = (io::stdin(), io::stdout());
    let (mut size, mut first, mut buf) = ((0, 0), Vec::new(), vec![0u8; 8192]);
    loop {
        // The shell's terminal is kept the size of this one.
        if let Ok(now) = terminal::size().map(|s| (s.0, s.1)) {
            let resize = Op::StreamResize {
                stream: ticket.clone(),
                cols: now.0,
                rows: now.1,
            };
            if now != size && client.call(resize).is_ok() {
                size = now;
            }
        }
        let mut fds = [
            PollFd::new(&stdin, PollFlags::IN),
            PollFd::new(stream, PollFlags::IN),
        ];
        match poll(&mut fds, Some(&BOUND)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => continue,
            Ok(_) => {}
            Err(_) => break,
        }
        let [keys, output] = fds.map(|f| !f.revents().is_empty());
        if output {
            let mut from = stream;
            let n = match from.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let bytes = buf.get(..n).unwrap_or_default();
            if first.len() < FIRST {
                first.extend_from_slice(bytes);
            }
            if out.write_all(bytes).and_then(|()| out.flush()).is_err() {
                break;
            }
        }
        if keys {
            // Straight from the terminal: nothing may be held back in a buffer the wait cannot see.
            let n = match rustix::io::read(&stdin, &mut *buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let mut to = stream;
            if to.write_all(buf.get(..n).unwrap_or_default()).is_err() {
                break;
            }
        }
    }
    first
}

/// Opens a shell in container `id` on this terminal (already out of the view's screen) and returns when it ends.
/// What could not be done is given back in words.
pub(super) fn open(
    engine: &Engine,
    model: &mut Model,
    rx: &Receiver<Msg>,
    id: &str,
) -> Result<(), String> {
    let Some(c) = model.containers.iter().find(|c| c.id == id).cloned() else {
        return Ok(());
    };
    let head = crumbs(&model.inv, &[&c.name, "shell"]).text("   ");
    let asleep = c.phase == ContainerPhase::Asleep;
    let before = c.last_wake.as_ref().map(|w| w.at_ms);
    if asleep {
        say(model.color, &head.clone().then(words::waking(&c)));
    }
    if let Some(ask) = route(&c, StackVerb::On).filter(|_| asleep) {
        engine.turn(&ask)?;
    }
    let mut client = engine.connect()?;
    let term = std::env::var("TERM").unwrap_or_else(|_| "xterm".into());
    let exec = Exec {
        container: id.to_owned(),
        argv: vec![words::PROGRAM.to_owned()],
        env: vec![format!("TERM={term}")],
        user: None,
        working_dir: None,
        tty: true,
    };
    // This waits through the wake of a sleeper: the engine answers once the container runs.
    let ticket = match client.call(Op::ContainerExec(Box::new(exec))) {
        Ok(Answer::Stream(ticket)) => ticket,
        Ok(_) => return Err("container.exec answered something else".into()),
        Err(f) => return Err(f.message),
    };
    catch_up(model, rx);
    let said = if asleep {
        woke(&mut client, model, &c, before)
    } else {
        None
    };
    say(model.color, &head.then(words::awake(said)));
    say(model.color, &words::leaving(&c));
    let stream = client.open(&ticket).map_err(|e| e.to_string())?;
    let first = carry(&mut client, &ticket, &stream);
    let first = String::from_utf8_lossy(&first);
    if words::is_missing(&first) {
        return Err(words::none(&c, &first));
    }
    Ok(())
}
