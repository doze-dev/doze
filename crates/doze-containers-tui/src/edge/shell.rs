//! A shell in a container: the live view steps aside, the terminal is handed to
//! `container.exec` with a terminal, and the view comes back when the shell ends. A sleeping container is woken by
//! the exec; the wait is named while it lasts, and said afterwards as the engine measured it.

use super::carry::{Left, carry};
use super::engine::{Engine, Reach};
use super::inbox::Inbox;
use super::{keys, now_ms, terminal};
use crate::model::Model;
use crate::msg::Msg;
use crate::update;
use doze_containers_client::control::{Answer, ContainerPhase, Exec, Op};
use doze_containers_client::{Client, LocalStream, StreamTicket};
use doze_containers_view::Container;
use doze_containers_view::logs::crumbs;
use doze_containers_view::stack::{StackVerb, route};
use doze_containers_view::{Line, Tone, shell as words, top};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::io::{self, Write as _};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// A shell that is there by then is opened without a word about the wait.
const SOON: Duration = Duration::from_millis(400);
/// After this long it is said that the engine does not answer; a sleeper may take as long to wake.
const LONG: Duration = Duration::from_secs(10);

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
/// What was typed before the shell had the terminal is not for the view behind it.
fn catch_up(model: &mut Model, rx: &Inbox, engine: &Engine) {
    for msg in rx.now() {
        if matches!(msg, Msg::Key(_) | Msg::Pasted(_)) {
            continue;
        }
        let (after, cmds) = update(model.clone(), msg, now_ms());
        *model = after;
        cmds.into_iter().for_each(|cmd| engine.ask(cmd));
    }
}

/// The wake the shell caused, as every surface says a wake: the one the view saw go by, else the one the engine
/// keeps on the container. The engine keeps it there before it answers the exec, while its event comes on the
/// view's other connection and may not have arrived yet; `all` is every container as the engine lists them after it,
/// and `before` the wake the container had until now.
fn woke(all: &[Container], model: &Model, c: &Container, before: Option<u64>) -> Option<Line> {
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
    let now = all.iter().find(|n| n.id == c.id)?;
    let w = now.last_wake.as_ref().filter(|w| Some(w.at_ms) != before)?;
    Some(top::woke_line(engine, w, Some(now), all, &model.inv))
}

/// A shell the engine has opened.
struct Opened {
    client: Client,
    ticket: StreamTicket,
    stream: LocalStream,
    /// Every container as listed after a wake.
    all: Vec<Container>,
}

/// Asks the engine for a shell in `c`, which waits through the wake of a sleeper: the engine answers once the
/// container runs. `None`: the person went back before it was asked for.
fn ask(reach: &Reach, c: &Container, left: &AtomicBool) -> Result<Option<Opened>, String> {
    let asleep = c.phase == ContainerPhase::Asleep;
    if let Some(ask) = route(c, StackVerb::On).filter(|_| asleep) {
        reach.turn(&ask)?;
    }
    let mut client = reach.connect()?;
    if left.load(Ordering::SeqCst) {
        return Ok(None);
    }
    let term = std::env::var("TERM").unwrap_or_else(|_| "xterm".into());
    let exec = Exec {
        container: c.id.clone(),
        argv: vec![words::PROGRAM.to_owned()],
        env: vec![format!("TERM={term}")],
        user: None,
        working_dir: None,
        tty: true,
    };
    let ticket = match client.call(Op::ContainerExec(Box::new(exec))) {
        Ok(Answer::Stream(ticket)) => ticket,
        Ok(_) => return Err("container.exec answered something else".into()),
        Err(f) => return Err(f.message),
    };
    let stream = client.open(&ticket).map_err(|e| e.to_string())?;
    let all = match asleep.then(|| client.call(Op::ContainerList)) {
        Some(Ok(Answer::Containers(all))) => Container::all(all),
        _ => Vec::new(),
    };
    Ok(Some(Opened {
        client,
        ticket,
        stream,
        all,
    }))
}

/// Waits until `done` can be read, for at most `bound`. What is typed meanwhile was typed at a shell that is not there:
/// it is dropped, and never reaches the one that opens. `Some(true)`: it is done; `Some(false)`: Ctrl-C.
fn waited(done: &UnixStream, bound: Option<Duration>) -> Option<bool> {
    let stdin = io::stdin();
    let until = bound.map(|b| Instant::now() + b);
    loop {
        if terminal::goes_on() {
            terminal::again();
        }
        let left = until.map(|u| u.saturating_duration_since(Instant::now()));
        let left = left.and_then(|l| Timespec::try_from(l).ok());
        let mut fds = [
            PollFd::new(&stdin, PollFlags::IN),
            PollFd::new(done, PollFlags::IN),
        ];
        match poll(&mut fds, left.as_ref()) {
            Ok(0) => return None,
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return Some(false),
        }
        let [typed, done] = fds.map(|f| !f.revents().is_empty());
        if typed {
            let mut buf = [0u8; 256];
            match rustix::io::read(&stdin, &mut buf) {
                Ok(n) if n > 0 && !buf.contains(&keys::INTERRUPT) => {}
                _ => return Some(false),
            }
        }
        if done {
            return Some(true);
        }
    }
}

/// The shell in `c` that the engine opens, waited for with the way back open. `None`: the person took it.
fn opened(engine: &Engine, color: bool, c: &Container) -> Result<Option<Opened>, String> {
    let (tell, done) = UnixStream::pair().map_err(|e| e.to_string())?;
    let (give, given) = channel();
    let left = Arc::new(AtomicBool::new(false));
    let (reach, of, gone) = (engine.reach(), c.clone(), Arc::clone(&left));
    std::thread::spawn(move || {
        let _ = give.send(ask(&reach, &of, &gone));
        drop(tell);
    });
    let mut answer = waited(&done, Some(SOON));
    if answer.is_none() {
        say(color, &words::opening(c));
        answer = waited(&done, Some(LONG));
    }
    if answer.is_none() {
        say(color, &words::silent());
        answer = waited(&done, None);
    }
    if answer != Some(true) {
        // One that is opened after this is closed again with its stream.
        left.store(true, Ordering::SeqCst);
        return Ok(None);
    }
    given.recv().map_err(|e| e.to_string())?
}

/// Opens a shell in container `id` on this terminal (already out of the view's screen) and returns when it ends.
/// What could not be done is given back in words.
pub(super) fn open(engine: &Engine, model: &mut Model, rx: &Inbox, id: &str) -> Result<(), String> {
    let Some(c) = model.containers.iter().find(|c| c.id == id).cloned() else {
        return Ok(());
    };
    let head = crumbs(&model.inv, &[&c.name, "shell"]).text("   ");
    let asleep = c.phase == ContainerPhase::Asleep;
    let before = c.last_wake.as_ref().map(|w| w.at_ms);
    if asleep {
        say(model.color, &head.clone().then(words::waking(&c)));
    }
    let Some(shell) = opened(engine, model.color, &c)? else {
        return Ok(());
    };
    catch_up(model, rx, engine);
    let said = if asleep {
        woke(&shell.all, model, &c, before)
    } else {
        None
    };
    say(model.color, &head.then(words::awake(said)));
    say(model.color, &words::leaving(&c));
    let color = model.color;
    let silent = || say(color, &words::silent());
    match carry(shell.client, &shell.ticket, &shell.stream, silent) {
        Left::Silent => Err(words::left_silent(&c)),
        Left::Ended(first) => {
            let first = String::from_utf8_lossy(&first);
            if words::is_missing(&first) {
                return Err(words::none(&c, &first));
            }
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "shell_tests.rs"]
pub(super) mod tests;
