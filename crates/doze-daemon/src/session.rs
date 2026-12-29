//! One client connection (Go's `Server.handleConn`): the hello, refused in Go's words on a mismatch, then requests
//! until the client goes. Everything is a task on the daemon's runtime: the connection's reader, its writer, and each
//! request and stream; `cancel` ends the stream it names.
//!
//! Frames reach the client through one writer task fed by a bounded queue ([`crate::outbox::OUTBOX`] frames, [`crate::Limits::outbox_bytes`] bytes), so they go out whole
//! and in the order they were queued, and a client that reads slowly (or not at all: `doze logs -f | less`, paused)
//! holds back only the tasks writing to it, which wait for room; never a runtime worker. It is not disconnected for it:
//! what one such client can hold is bounded by the queue, [`crate::Limits::in_flight`] and
//! [`crate::Limits::connections`]. A client that sends no hello within [`crate::Limits::hello`] is closed, so silent
//! sockets cannot hold the connection slots.

use crate::outbox::{Out, gone, write_out};
pub(crate) use crate::outbox::{Writer, send};
use crate::{Daemon, Open, lock, stop_asked, topics, unary};
use doze_control::codec::{self, CodecError, Decoder};
use doze_control::{Build, Frame, Hello, Op, PROTO_VERSION, Request, Response};
use doze_os::local_async::{ReadHalf, WriteHalf};
use doze_os::task::boxed;
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};

/// What ends each stream of this connection, by request id.
type Streams = Arc<Mutex<BTreeMap<u64, watch::Sender<bool>>>>;

/// The connection's read half and what it has read but not yet decoded.
struct Reader {
    r: ReadHalf,
    dec: Decoder,
}

impl Reader {
    // fuzz:parser fuzz_session
    /// The next request; `None` once the client has gone (the bytes after the hello: `fuzz_session` sends any).
    async fn next(&mut self) -> Option<Result<Request, CodecError>> {
        let mut buf = [0u8; 8192];
        loop {
            match self.dec.next_frame::<Request>() {
                Ok(Some(req)) => return Some(Ok(req)),
                Ok(None) => {}
                Err(e) => return Some(Err(e)),
            }
            match self.r.read(&mut buf).await {
                Ok(0) | Err(_) => return None,
                Ok(n) => self.dec.push(buf.get(..n).unwrap_or_default()),
            }
        }
    }
}

/// Go's words for a client that speaks another protocol, or none.
pub(crate) fn mismatch(hello: Option<&Hello>) -> String {
    let spoke = hello.map_or_else(
        || "no protocol version".to_owned(),
        |h| format!("protocol {}", h.proto),
    );
    format!(
        "this daemon speaks control protocol {PROTO_VERSION} and the client sent {spoke} — they are different versions of doze; run `doze down` and try again"
    )
}

fn refusal(error: String) -> Frame {
    Frame {
        error,
        ..Frame::default()
    }
}

/// Reads the hello and answers it with the doze this daemon runs; `false` if the connection is refused or gone.
async fn greet(w: &Writer, reader: &mut Reader, build: &Build) -> bool {
    let first = match reader.next().await {
        Some(Ok(r)) => r,
        Some(Err(e)) => {
            let _ = send(w, &refusal(format!("bad request: {e}"))).await;
            return false;
        }
        None => return false,
    };
    match &first.hello {
        Some(h) if h.proto == PROTO_VERSION => {
            if !h.client.is_empty() {
                tracing::debug!(client = %h.client, "control: hello");
            }
            let hello = Hello {
                proto: PROTO_VERSION,
                client: String::new(),
                doze: (!build.version.is_empty()).then(|| build.clone()),
            };
            let frame = Frame {
                hello: Some(hello),
                ..Frame::default()
            };
            send(w, &frame).await.is_ok()
        }
        other => {
            let _ = send(w, &refusal(mismatch(other.as_ref()))).await;
            false
        }
    }
}

/// How long telling a turned-away client why may take: one short frame into an empty socket, so only a client that
/// is not there at all waits it out.
const TURN_AWAY: Duration = Duration::from_millis(200);

/// A connection past the cap: told so in place of the hello's answer, and closed. It holds no connection slot. What the
/// client sends meanwhile (its hello) is read and dropped for a moment first: closing at once would fail the client's
/// own write of its hello, before it could read why.
pub(crate) async fn turn_away(mut r: ReadHalf, mut w: WriteHalf, open: usize) {
    let f = refusal(format!(
        "the daemon is serving {open} control connections, the most it takes; close one (a `doze logs -f`, a second app) and try again"
    ));
    if let Ok(line) = codec::encode(&f) {
        let _ = tokio::time::timeout(TURN_AWAY, w.write_all(&line)).await;
    }
    let _ = tokio::time::timeout(TURN_AWAY, w.shutdown()).await;
    let mut sink = [0u8; 1024];
    let _ = tokio::time::timeout(TURN_AWAY, async {
        while matches!(r.read(&mut sink).await, Ok(n) if n > 0) {}
    })
    .await;
}

/// Serves one connection until its client goes. `open` is its connection slot, `all` the daemon's places for requests
/// and streams over every connection. Once `leaves` says so it takes no more requests: it answers those it took, and says
/// that it leaves ([`Frame::leaving`]), so the client knows that whatever got no answer was never begun.
pub(crate) async fn serve(
    d: Daemon,
    r: ReadHalf,
    w: WriteHalf,
    open: Arc<Open>,
    all: Arc<Semaphore>,
    mut leaves: watch::Receiver<bool>,
) {
    let limits = d.limits;
    let why = crate::share::leaving(&d);
    let (tx, rx) = Writer::new(limits.outbox_bytes);
    let writer = doze_os::task::spawn(write_out(w, rx, Arc::clone(&tx.bytes)));
    let mut reader = Reader {
        r,
        dec: Decoder::new(),
    };
    // A client says hello at once (doze-control's waits HELLO_TIMEOUT for the answer): one that does not is closed.
    let hello = greet(&tx, &mut reader, &d.inner.info.build);
    let greeted = tokio::select! {
        g = tokio::time::timeout(limits.hello, hello) => g.unwrap_or(false),
        () = stop_asked(&mut leaves) => return say_leaving(&tx, writer, why).await,
    };
    if greeted {
        let (asked, mut answered) = mpsc::channel(1);
        let conn = Conn {
            d,
            w: tx,
            streams: Arc::default(),
            in_flight: Arc::new(Semaphore::new(limits.in_flight)),
            all,
            open,
            asked,
        };
        let left = tokio::select! {
            () = conn.take_requests(&mut reader) => false,
            () = stop_asked(&mut leaves) => true,
        };
        let Conn {
            w, streams, asked, ..
        } = conn;
        if left {
            // Ends when the last request that holds a copy has queued its answer.
            drop(asked);
            let _ = answered.recv().await;
            say_leaving(&w, writer, why).await;
        }
        // The client went away, or is told to: the streams it started end with it (unary requests run on, holding its slot).
        for end in lock(&streams).values() {
            let _ = end.send(true);
        }
        return;
    }
    // The writer ends on its own once every task holding the queue has let it go: what they queued still goes.
    drop(writer);
}

/// The last frame to this client, written before this comes back.
async fn say_leaving(w: &Writer, writer: tokio::task::JoinHandle<()>, why: &str) {
    if let Ok(line) = codec::encode(&Frame::leaving(why)) {
        let _ = w.tx.send(Out::Last(line)).await;
        let _ = writer.await;
    }
}

/// One greeted connection: the daemon, the client's queue, its streams, and the places its requests take.
struct Conn {
    d: Daemon,
    w: Writer,
    streams: Streams,
    /// This connection's places ([`crate::Limits::in_flight`]).
    in_flight: Arc<Semaphore>,
    /// The daemon's ([`crate::Limits::all_in_flight`]).
    all: Arc<Semaphore>,
    open: Arc<Open>,
    /// A copy is held by each request that is not answered yet.
    asked: mpsc::Sender<()>,
}

/// What a running request or stream holds until it ends, whether or not its client is still there: its place on its
/// connection and in the daemon, and its connection's slot (so the connection cap bounds what gone clients left
/// running too).
pub(crate) struct Held {
    _conn: OwnedSemaphorePermit,
    _all: OwnedSemaphorePermit,
    _open: Arc<Open>,
    /// A request's, not a stream's ([`Conn::asked`]).
    _asked: Option<mpsc::Sender<()>>,
}

impl Conn {
    /// Starts each request of the client, until it is gone or says something that is none.
    async fn take_requests(&self, reader: &mut Reader) {
        loop {
            let next = tokio::select! {
                n = reader.next() => n,
                // The writer could not write to the client: it has gone.
                () = self.w.closed() => None,
            };
            match next {
                Some(Ok(req)) => {
                    if self.dispatch(req).await.is_err() {
                        return;
                    }
                }
                Some(Err(e)) => {
                    let _ = send(&self.w, &refusal(format!("bad request: {e}"))).await;
                    return;
                }
                None => return,
            }
        }
    }

    /// Starts `req` as a task of its own; `Err` once the connection is gone.
    async fn dispatch(&self, req: Request) -> io::Result<()> {
        if req.known_op() == Some(Op::Cancel) {
            if let Some(end) = lock(&self.streams).get(&req.id) {
                let _ = end.send(true);
            }
            return Ok(());
        }
        let held = match self.places(!req.is_stream()) {
            Ok(h) => h,
            Err(busy) => {
                let busy = Response {
                    error: busy,
                    ..Response::default()
                };
                return send(&self.w, &reply(req.id, busy)).await;
            }
        };
        let (d, w) = (self.d.clone(), self.w.clone());
        if !req.is_stream() {
            spawn_unary(w, held, req.id, move || async move {
                unary::answer(&d, &req).await
            });
            return Ok(());
        }
        let (tx, rx) = watch::channel(false);
        let taken = {
            let mut open = lock(&self.streams);
            let taken = open.contains_key(&req.id);
            if !taken {
                open.insert(req.id, tx);
            }
            taken
        };
        if taken {
            let r = Response {
                error: format!(
                    "request id {} is already an open stream on this connection; cancel it, or use another id",
                    req.id
                ),
                ..Response::default()
            };
            return send(&w, &reply(req.id, r)).await;
        }
        // An id used again for a new stream (its last one has ended) writes again.
        w.tx.send(Out::Reopen(req.id)).await.map_err(|_| gone())?;
        let id = req.id;
        let w2 = w.clone();
        spawn_stream(w, Arc::clone(&self.streams), held, id, move || async move {
            topics::run(&d, &w2, &req, rx).await
        });
        Ok(())
    }

    /// A place on this connection and one in the daemon, or why there is none. `answers`: for a request that is answered
    /// once.
    fn places(&self, answers: bool) -> Result<Held, String> {
        let Ok(conn) = Arc::clone(&self.in_flight).try_acquire_owned() else {
            let cap = self.d.limits.in_flight;
            return Err(format!(
                "this connection has {cap} requests and streams running, the most the daemon runs for one client; wait for one to end, or cancel a stream"
            ));
        };
        let Ok(all) = Arc::clone(&self.all).try_acquire_owned() else {
            let cap = self.d.limits.all_in_flight;
            return Err(format!(
                "the daemon is running {cap} requests and streams, the most it runs at once (requests whose clients have gone included); wait a moment and try again"
            ));
        };
        Ok(Held {
            _conn: conn,
            _all: all,
            _open: Arc::clone(&self.open),
            _asked: answers.then(|| self.asked.clone()),
        })
    }
}

/// Runs a stream on a task of its own; whatever happens (an end, an error, a panic), its last frame is queued, then its
/// map entry and its places go, and a stream that panicked is ended with an error.
fn spawn_stream<F, Fut>(w: Writer, streams: Streams, held: Held, id: u64, run: F)
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Option<Frame>> + Send + 'static,
{
    doze_os::task::spawn(async move {
        let ran = caught(run()).await;
        let last = ran.unwrap_or_else(|error| {
            Some(Frame {
                id,
                end: true,
                error,
                ..Frame::default()
            })
        });
        // Its `end` is queued while the id is still open: a new stream on the same id is refused until then, so its
        // `Reopen` can never come before this `end` and have its frames dropped as this stream's. The entry goes right
        // after, with no wait between: a client that reuses the id the instant it reads the `end` can, rarely, be told
        // it is still open (an error it can retry), never silently lose a stream.
        if let Some(f) = last {
            let _ = send(&w, &f).await;
        }
        lock(&streams).remove(&id);
        drop(held);
    });
}

/// Answers a unary request on a task of its own; its places go once the answer is queued, whatever happened.
fn spawn_unary<F, Fut>(w: Writer, held: Held, id: u64, answer: F)
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Response> + Send + 'static,
{
    doze_os::task::spawn(async move {
        let response = caught(answer()).await.unwrap_or_else(|error| Response {
            error,
            ..Response::default()
        });
        let _ = send(&w, &reply(id, response)).await;
        drop(held);
    });
}

/// Runs `fut` as a task of its own and waits for it; `Err` with what to tell the client if it panicked (a release build
/// aborts on a panic instead: this is for every other build, tests included).
async fn caught<T: Send + 'static>(
    fut: impl std::future::Future<Output = T> + Send + 'static,
) -> Result<T, String> {
    tokio::spawn(boxed(fut)).await.map_err(|e| {
        tracing::error!("control: a request's handler failed: {e}");
        "the daemon failed while answering this request (a bug; its log says more)".to_owned()
    })
}

pub(crate) fn reply(id: u64, response: Response) -> Frame {
    Frame {
        id,
        response: Some(response),
        ..Frame::default()
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
