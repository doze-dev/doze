//! One blocking connection to the engine.

use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use doze_containers_proto::control::{
    Answer, Event, Frame, FrameBody, Greeting, Op, Request, StatsView,
};
use doze_containers_proto::{CONTROL_PROTO, ErrorCode, Fault, StreamTicket, wire};
use doze_local::LocalStream;

use crate::error::ConnectError;
use crate::patience::{self, HELLO_WITHIN, LOOKS_WITHIN, Silent};
use crate::polled::{Polled, Still};

fn too_long(most: usize) -> io::Error {
    let why = format!("it sent a line longer than {} MB", most >> 20);
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// Reads one line into `line`, and no more than `most` bytes of it: what sends more is no engine. It takes the memory of what
/// came.
fn one_line(from: &mut impl BufRead, line: &mut Vec<u8>, most: usize) -> io::Result<usize> {
    let n = io::Read::take(from, most as u64 + 1).read_until(b'\n', line)?;
    match n > most && !line.ends_with(b"\n") {
        true => Err(too_long(most)),
        false => Ok(n),
    }
}

/// The first line of a stream just opened, a byte at a time so that none of the stream goes with it.
fn first_line(stream: &LocalStream, most: usize) -> io::Result<Vec<u8>> {
    let (mut line, mut byte) = (Vec::new(), [0u8; 1]);
    while stream.read_within(&mut byte, Some(HELLO_WITHIN))? == 1 && byte != *b"\n" {
        line.push(byte[0]);
        if line.len() > most {
            return Err(too_long(most));
        }
    }
    Ok(line)
}

/// One connection, one request at a time. A stream ([`Client::stream`]) holds the connection until it ends; a
/// program that wants events while it asks other things opens a second client.
#[derive(Debug)]
pub struct Client {
    path: PathBuf,
    /// The last call was given up, for nothing was said to it.
    silent: Option<Silent>,
    who: String,
    version: String,
    stream: LocalStream,
    reader: BufReader<Polled>,
    next: u64,
    engine_version: String,
    /// The connection failed, or the engine said nothing for too long.
    lost: bool,
}

fn broken(e: impl std::fmt::Display) -> Fault {
    Fault::new(
        ErrorCode::Internal,
        format!("the connection to the engine failed: {e}"),
    )
}

/// What the engine's first line says: its hello, or why it refused ours.
fn greeted(line: &[u8], socket: &Path) -> Result<String, ConnectError> {
    if let Ok(Greeting { hello }) = wire::decode::<Greeting>(line) {
        if hello.proto == CONTROL_PROTO {
            return Ok(hello.version);
        }
        let version = Some(hello.version).filter(|v| !v.is_empty());
        return Err(ConnectError::Protocol {
            message: format!(
                "the engine at {} speaks control protocol {} and this client {CONTROL_PROTO}: they come from different versions of Doze",
                socket.display(),
                hello.proto
            ),
            engine_proto: Some(hello.proto),
            engine_version: version,
        });
    }
    let message = match wire::decode::<Frame>(line) {
        Ok(Frame {
            body: FrameBody::Err(fault),
            ..
        }) => format!(
            "the engine at {} refused this client (control protocol {CONTROL_PROTO}): {}",
            socket.display(),
            fault.message
        ),
        _ => format!(
            "what answers at {} does not speak Doze Containers' control protocol {CONTROL_PROTO}",
            socket.display()
        ),
    };
    Err(ConnectError::Protocol {
        message,
        engine_proto: None,
        engine_version: None,
    })
}

impl Client {
    /// Connects to the engine's control socket and exchanges hellos, naming itself `client`. See
    /// [`Client::connect_as`].
    ///
    /// # Errors
    /// As [`Client::connect_as`].
    pub fn connect(socket: &Path) -> Result<Self, ConnectError> {
        Self::connect_as(socket, "client", env!("CARGO_PKG_VERSION"))
    }

    /// Connects to the engine's control socket (`RUN/engine.sock`, or the Docker socket, which speaks both) and
    /// exchanges hellos. `who` names this client in the engine's log (`cli`, `app`, `aws`); `version` is its own.
    ///
    /// The hello is waited for as [`crate::patience`] says, and so is every answer after it: nobody who
    /// asks waits for ever on an engine that hangs.
    ///
    /// # Errors
    /// [`ConnectError::NoEngine`] when nothing answers, [`ConnectError::Protocol`] when what answers is an engine
    /// of another protocol (or not an engine), [`ConnectError::Silent`] when one runs and says nothing.
    pub fn connect_as(socket: &Path, who: &str, version: &str) -> Result<Self, ConnectError> {
        let limit = patience::hello_within(socket, HELLO_WITHIN);
        Self::greeted_within(socket, who, version, limit)
    }

    /// As [`Client::connect_as`], for a caller that must not wait for ever: an engine that says nothing for `limit`,
    /// to a request, fails that call; to the hello it has no longer than [`crate::patience`] gives it, for that is nothing
    /// to work on. What was asked may still be done, and the connection is of no
    /// more use: the answer may come yet.
    ///
    /// # Errors
    /// As [`Client::connect_as`].
    pub fn connect_within(
        socket: &Path,
        who: &str,
        version: &str,
        limit: Duration,
    ) -> Result<Self, ConnectError> {
        let hello = limit.min(patience::hello_within(socket, LOOKS_WITHIN));
        let mut c = Self::greet(socket, who, version, hello)?;
        c.reader.get_mut().limited(Some(limit));
        Ok(c)
    }

    /// As [`Client::connect_as`], but an engine that does not answer the hello within `limit` fails. That limit ends with the
    /// hello: a request may then take as long as it needs, as the stop of a database does.
    ///
    /// # Errors
    /// As [`Client::connect_within`].
    pub fn greeted_within(
        socket: &Path,
        who: &str,
        version: &str,
        limit: Duration,
    ) -> Result<Self, ConnectError> {
        let mut c = Self::greet(socket, who, version, limit)?;
        c.reader.get_mut().limited(None);
        Ok(c)
    }

    fn greet(
        socket: &Path,
        who: &str,
        version: &str,
        limit: Duration,
    ) -> Result<Self, ConnectError> {
        let no_engine = |why| ConnectError::NoEngine {
            socket: socket.to_owned(),
            why,
        };
        let mut stream = LocalStream::connect(socket).map_err(no_engine)?;
        let hello = wire::encode(&Greeting::client(who, version))
            .map_err(|f| ConnectError::Broken(f.message))?;
        // An engine that hangs takes nothing either, once what the system holds for it is full.
        let _ = stream.set_write_timeout(Some(limit.max(LOOKS_WITHIN)));
        stream
            .write_all(&hello)
            .map_err(|e| ConnectError::Broken(e.to_string()))?;
        let read_half = stream
            .try_clone()
            .map_err(|e| ConnectError::Broken(e.to_string()))?;
        let mut reader = BufReader::new(Polled::new(read_half, Some(limit)));
        let mut line = Vec::new();
        match one_line(&mut reader, &mut line, wire::MAX_LINE) {
            Ok(0) => return Err(ConnectError::Broken("it closed".into())),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                return Err(ConnectError::Silent(Silent::at(socket, limit)));
            }
            Err(e) => return Err(ConnectError::Broken(e.to_string())),
        }
        let engine_version = greeted(line.trim_ascii_end(), socket)?;
        Ok(Self {
            path: socket.to_owned(),
            silent: None,
            who: who.to_owned(),
            version: version.to_owned(),
            stream,
            reader,
            next: 1,
            engine_version,
            lost: false,
        })
    }

    /// Connects through a run directory's control socket.
    ///
    /// # Errors
    /// As [`Client::connect_as`].
    pub fn connect_run(run: &Path, who: &str, version: &str) -> Result<Self, ConnectError> {
        Self::connect_as(&crate::socket(run), who, version)
    }

    /// From now on a wait for the engine that is not over at `at` fails: for a caller that must not be held by a stream
    /// that says nothing, as `stats` does while the VM is asleep.
    pub fn give_up_at(&mut self, at: std::time::Instant) {
        self.reader.get_mut().until = Some(at);
    }

    /// From now on `ask` is called every `every` while the engine says nothing, and a wait ends with what it says
    /// against it: for a stream that rightly says nothing for long, as a pull does while one large layer comes.
    pub fn ask_while_waiting(
        &mut self,
        every: Duration,
        ask: impl FnMut() -> Result<(), String> + Send + 'static,
    ) {
        self.reader.get_mut().still = Some(Still {
            every,
            last: std::time::Instant::now(),
            ask: Box::new(ask),
        });
    }

    /// The engine's version, from its hello.
    #[must_use]
    pub fn engine_version(&self) -> &str {
        &self.engine_version
    }

    /// The engine at this socket said nothing to the last call.
    #[must_use]
    pub fn went_silent(&self) -> Option<(&Path, &Silent)> {
        Some((&self.path, self.silent.as_ref()?))
    }

    /// The engine is not heard any more, so what the last call asked for may have been done all the same.
    #[must_use]
    pub fn is_lost(&self) -> bool {
        self.lost
    }

    fn send(&mut self, op: Op) -> Result<u64, Fault> {
        let id = self.next;
        self.next += 1;
        let line = wire::encode(&Request { id, op })?;
        let sent = self.stream.write_all(&line);
        self.lost = sent.is_err();
        sent.map_err(broken)?;
        Ok(id)
    }

    fn frame(&mut self) -> Result<Frame, Fault> {
        let mut line = Vec::new();
        let why = match one_line(&mut self.reader, &mut line, wire::MAX_ANSWER) {
            Ok(n) if n > 0 => return wire::decode(&line),
            Ok(_) => broken("it closed"),
            Err(e) => broken(e),
        };
        self.lost = true;
        Err(why)
    }

    /// Sends a unary request and waits for its answer.
    ///
    /// # Errors
    /// The engine's fault, or `internal` if the connection fails.
    pub fn call(&mut self, op: Op) -> Result<Answer, Fault> {
        let before = self.reader.get_ref().patience();
        self.be_patient(patience::is_a_look(&op));
        let said = self.answer(op);
        let silent = self.reader.get_mut().silent.take();
        self.reader.get_mut().be_again(before);
        match (said, silent) {
            // Not the connection's end but the caller's: the engine may answer yet.
            (Err(_), Some(waited)) => {
                let silent = Silent::at(&self.path, waited);
                let fault = silent.fault();
                self.silent = Some(silent);
                Err(fault)
            }
            (said, _) => said,
        }
    }

    /// How long the next answer is waited for, unless the caller said that ([`crate::patience`]).
    fn be_patient(&mut self, is_a_look: bool) {
        let (path, reader) = (self.path.clone(), self.reader.get_mut());
        if reader.is_limited() {
            return;
        }
        if is_a_look {
            reader.limit = Some(LOOKS_WITHIN);
            return;
        }
        reader.still = Some(Still::greeting(path, patience::WATCH));
    }

    fn answer(&mut self, op: Op) -> Result<Answer, Fault> {
        let id = self.send(op)?;
        loop {
            let frame = self.frame()?;
            if frame.id != id {
                continue;
            }
            match frame.body {
                FrameBody::Ok(answer) => return Ok(answer),
                FrameBody::Err(fault) => return Err(fault),
                FrameBody::Event(_) | FrameBody::End {} => {}
            }
        }
    }

    /// Sends a stream request and gives every event to `each` until the stream ends or `each` says stop
    /// (`false`), which cancels it.
    ///
    /// # Errors
    /// The engine's fault, or `internal` if the connection fails (an engine that exits idle ends a `stats`
    /// stream this way).
    pub fn stream(&mut self, op: Op, mut each: impl FnMut(Event) -> bool) -> Result<(), Fault> {
        let id = self.send(op)?;
        loop {
            let frame = self.frame()?;
            if frame.id != id {
                continue;
            }
            match frame.body {
                FrameBody::Ok(_) => {}
                FrameBody::Err(fault) => return Err(fault),
                FrameBody::End {} => return Ok(()),
                FrameBody::Event(event) => {
                    if !each(event) {
                        let _ = self.send(Op::Cancel { target: id });
                        return Ok(());
                    }
                }
            }
        }
    }

    /// `events {since}`: what happens, from event number `since` on (`None`: only from now), until `each` says
    /// stop. Never wakes anything.
    ///
    /// # Errors
    /// As [`Client::stream`].
    pub fn events(
        &mut self,
        since: Option<u64>,
        each: impl FnMut(Event) -> bool,
    ) -> Result<(), Fault> {
        self.stream(
            Op::Events {
                since,
                stock: false,
            },
            each,
        )
    }

    /// `events {since, stock}`: as [`Client::events`], with the stock's events too (images, volumes and the disk,
    /// [`EventKind::is_stock`]): what a client that shows them follows, so that it never reads the lists again but on
    /// a new connection. An engine that does not know `stock` sends none of them.
    ///
    /// [`EventKind::is_stock`]: doze_containers_proto::control::EventKind::is_stock
    ///
    /// # Errors
    /// As [`Client::stream`].
    pub fn events_and_stock(
        &mut self,
        since: Option<u64>,
        each: impl FnMut(Event) -> bool,
    ) -> Result<(), Fault> {
        self.stream(Op::Events { since, stock: true }, each)
    }

    /// `stats`: a sample of the running containers every `interval_ms` while the VM is awake (`at_ms` is when),
    /// until `each` says stop. Never wakes anything and keeps nothing up.
    ///
    /// # Errors
    /// As [`Client::stream`].
    pub fn stats(
        &mut self,
        interval_ms: Option<u32>,
        mut each: impl FnMut(u64, StatsView) -> bool,
    ) -> Result<(), Fault> {
        self.stream(Op::Stats { interval_ms }, |event| match event.kind {
            doze_containers_proto::control::EventKind::Stats(view) => each(event.at_ms, view),
            _ => true,
        })
    }

    /// Opens the byte stream a ticket stands for (logs, attach, exec), on a connection of its own.
    ///
    /// # Errors
    /// The engine refuses the ticket (its message is the error's), or the connection fails.
    pub fn open(&self, ticket: &StreamTicket) -> io::Result<LocalStream> {
        let mut stream = LocalStream::connect(&self.path)?;
        let hello = Greeting::stream(&self.who, &self.version, ticket.clone());
        stream.write_all(&wire::encode(&hello).map_err(io::Error::other)?)?;
        let line = first_line(&stream, wire::MAX_ANSWER)?;
        match wire::decode::<Greeting>(&line) {
            Ok(_) => Ok(stream),
            Err(_) => Err(io::Error::other(
                match wire::decode::<Frame>(&line).map(|f| f.body) {
                    Ok(FrameBody::Err(fault)) => fault.message,
                    _ => String::from_utf8_lossy(&line).into_owned(),
                },
            )),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::io::Read as _;

    #[test]
    fn the_first_line_of_a_stream_has_a_limit_and_leaves_the_rest() {
        let (ours, mut theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut ours = LocalStream::from(ours);
        theirs.write_all(b"12345\nrest").unwrap();
        assert_eq!(first_line(&ours, 5).unwrap(), b"12345");
        let mut rest = [0; 4];
        ours.read_exact(&mut rest).unwrap();
        assert_eq!(&rest, b"rest");
        theirs.write_all(b"123456\n").unwrap();
        let e = first_line(&ours, 5).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
    }
}
