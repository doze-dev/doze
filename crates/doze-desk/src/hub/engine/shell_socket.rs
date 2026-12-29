//! The socket side of a container's shell. One thread opens it and then reads the shell; a second writes keys and
//! sizes to it. The engine's word of how it ended comes on the hub's events thread, which hands it to the closure
//! registered under the stream's ticket.

use std::io::{Read, Write};
use std::net::Shutdown;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use doze_containers_client::control::{Answer, Exec, Op};
use doze_containers_client::{Client, LocalStream, StreamTicket};
use doze_containers_view::shell::{PROGRAMS, is_missing, tab};

use crate::containers::shell::{ShellIn, ShellOut};
use crate::hub::Shared;
use crate::stack::lock;

/// How long, after the shell's output ends, the engine's word of its exit code is waited for.
const EXIT_WAIT: Duration = Duration::from_secs(3);
/// How long a shell's first words are waited for before it is shown without.
const PROMPT_WAIT: Duration = Duration::from_secs(3);
/// The most read at once.
const CHUNK: usize = 64 * 1024;

/// An open shell, before its bytes are carried.
struct Opened {
    client: Client,
    ticket: StreamTicket,
    stream: LocalStream,
    program: &'static str,
    first: Vec<u8>,
    /// Signalled when the engine has said how it ended.
    told: Receiver<()>,
}

/// Opens the shell and carries it, on threads of its own.
pub(super) fn start(
    shared: &Arc<Shared>,
    socket: PathBuf,
    (name, size): (String, (u16, u16)),
    keys: Receiver<ShellIn>,
    out: Sender<ShellOut>,
) {
    let weak = Arc::downgrade(shared);
    let _ = thread::Builder::new()
        .name("doze-desk shell".into())
        .spawn(move || match open(&weak, &socket, &name, &out) {
            Ok(o) => carry(&weak, o, size, keys, &out),
            Err(why) => {
                let _ = out.send_blocking(ShellOut::Failed(why));
            }
        });
}

fn exec(name: &str, program: &str) -> Op {
    Op::ContainerExec(Box::new(Exec {
        container: name.to_owned(),
        argv: vec![program.to_owned()],
        env: vec![
            "TERM=xterm-256color".to_owned(),
            "COLORTERM=truecolor".to_owned(),
        ],
        user: None,
        working_dir: None,
        tty: true,
    }))
}

/// One program tried: opened, or not in the image (the engine's words).
enum Tried {
    Opened(Box<Opened>),
    Missing(String),
}

/// `bash`, then `sh` when the image has no bash.
fn open(
    weak: &Weak<Shared>,
    socket: &Path,
    name: &str,
    out: &Sender<ShellOut>,
) -> Result<Opened, String> {
    let mut said = String::new();
    for program in PROGRAMS {
        match try_one(weak, socket, (name, program), out)? {
            Tried::Opened(o) => return Ok(*o),
            Tried::Missing(why) => said = why,
        }
    }
    Err(tab::no_shell(&said))
}

fn try_one(
    weak: &Weak<Shared>,
    socket: &Path,
    (name, program): (&str, &'static str),
    out: &Sender<ShellOut>,
) -> Result<Tried, String> {
    // It may wake the container first, which takes as long as it takes.
    let mut client = super::super::dial::act(socket)?;
    let ticket = match client.call(exec(name, program)) {
        Ok(Answer::Stream(t)) => t,
        Ok(_) => return Err("container.exec answered something else".to_owned()),
        Err(f) if f.exit_code == Some(127) || is_missing(&f.message) => {
            return Ok(Tried::Missing(f.message));
        }
        Err(f) => return Err(f.message),
    };
    let stream = match client.open(&ticket) {
        Ok(s) => s,
        Err(e) if is_missing(&e.to_string()) => return Ok(Tried::Missing(e.to_string())),
        Err(e) => return Err(e.to_string()),
    };
    let told = register(weak, &ticket, out.clone());
    let mut first = vec![0; CHUNK];
    // A shell that says nothing (no prompt) is open all the same.
    let _ = stream.set_read_timeout(Some(PROMPT_WAIT));
    let n = (&stream).read(&mut first).unwrap_or(0);
    let _ = stream.set_read_timeout(None);
    first.truncate(n);
    let text = String::from_utf8_lossy(&first);
    // The engine writes why a program could not start where its output would be, and ends the stream.
    if is_missing(&text) && text.contains(&format!("\"{program}\"")) {
        unregister(weak, &ticket);
        return Ok(Tried::Missing(text.into_owned()));
    }
    Ok(Tried::Opened(Box::new(Opened {
        client,
        ticket,
        stream,
        program,
        first,
        told,
    })))
}

/// Hands the engine's word of how the shell ended to the app, as soon as the hub hears it.
fn register(weak: &Weak<Shared>, ticket: &StreamTicket, out: Sender<ShellOut>) -> Receiver<()> {
    let (tx, told) = async_channel::bounded(1);
    if let Some(shared) = weak.upgrade() {
        let ended = move |code: i32| {
            let _ = tx.try_send(());
            let _ = out.try_send(ShellOut::Ended(Some(code)));
        };
        lock(&shared.shells)
            .0
            .insert(ticket.0.clone(), Box::new(ended));
    }
    told
}

fn unregister(weak: &Weak<Shared>, ticket: &StreamTicket) {
    if let Some(shared) = weak.upgrade() {
        lock(&shared.shells).0.remove(&ticket.0);
    }
}

/// Writes keys and sizes until the app drops its link, then hangs up (the engine hangs up on the shell).
fn write(
    mut client: Client,
    ticket: StreamTicket,
    mut stream: LocalStream,
    keys: &Receiver<ShellIn>,
) {
    while let Ok(k) = keys.recv_blocking() {
        match k {
            ShellIn::Keys(b) => {
                if stream.write_all(&b).is_err() {
                    break;
                }
            }
            ShellIn::Size(cols, rows) => {
                let op = Op::StreamResize {
                    stream: ticket.clone(),
                    cols,
                    rows,
                };
                let _ = client.call(op);
            }
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

/// Carries the shell: its output to the app until it ends, then how it ended.
fn carry(
    weak: &Weak<Shared>,
    o: Opened,
    (cols, rows): (u16, u16),
    keys: Receiver<ShellIn>,
    out: &Sender<ShellOut>,
) {
    let Opened {
        mut client,
        ticket,
        stream,
        program,
        first,
        told,
    } = o;
    let (Ok(writing), true) = (
        stream.try_clone(),
        out.send_blocking(ShellOut::Began(program.to_owned()))
            .is_ok(),
    ) else {
        return;
    };
    let size = Op::StreamResize {
        stream: ticket.clone(),
        cols,
        rows,
    };
    let _ = client.call(size);
    let t = ticket.clone();
    let _ = thread::Builder::new()
        .name("doze-desk shell write".into())
        .spawn(move || write(client, t, writing, &keys));
    let mut buf = first;
    loop {
        if !buf.is_empty()
            && out
                .send_blocking(ShellOut::Bytes(std::mem::take(&mut buf)))
                .is_err()
        {
            break;
        }
        buf.resize(CHUNK, 0);
        match (&stream).read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.truncate(n),
        }
    }
    let _ = stream.shutdown(Shutdown::Read);
    if crate::select::block_on(told.recv(), Some(Instant::now() + EXIT_WAIT)).is_none() {
        unregister(weak, &ticket);
        let _ = out.send_blocking(ShellOut::Ended(None));
    }
}
