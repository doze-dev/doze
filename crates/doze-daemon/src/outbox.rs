//! The queue to one client: frames in the order the connection's tasks queue them, written whole by one task, and
//! bounded in frames and in bytes so a client that stops reading holds back only the tasks writing to it.

use doze_control::Frame;
use doze_control::codec;
use doze_os::local_async::WriteHalf;
use std::collections::BTreeSet;
use std::io;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

/// How many frames wait for one client before the tasks writing to it wait too.
pub(crate) const OUTBOX: usize = 256;

/// The write half's queue, shared by the tasks answering the connection: at most [`OUTBOX`] frames and
/// [`crate::Limits::outbox_bytes`] bytes wait in it.
#[derive(Debug, Clone)]
pub(crate) struct Writer {
    pub(crate) tx: mpsc::Sender<Out>,
    /// The bytes that may wait: a frame takes its length (at most all of them) until it is written.
    pub(crate) bytes: Arc<Semaphore>,
    budget: u32,
}

impl Writer {
    /// A queue of at most `budget` bytes (and [`OUTBOX`] frames), and what the writer task reads it from.
    pub(crate) fn new(budget: usize) -> (Writer, mpsc::Receiver<Out>) {
        let budget = u32::try_from(budget.max(1))
            .unwrap_or(u32::MAX)
            .min(u32::try_from(Semaphore::MAX_PERMITS).unwrap_or(u32::MAX));
        let (tx, rx) = mpsc::channel(OUTBOX);
        let bytes = Arc::new(Semaphore::new(
            usize::try_from(budget).unwrap_or(usize::MAX),
        ));
        (Writer { tx, bytes, budget }, rx)
    }

    /// Whether the client has gone (the writer could not write to it).
    pub(crate) fn is_closed(&self) -> bool {
        self.tx.is_closed()
    }

    pub(crate) async fn closed(&self) {
        self.tx.closed().await;
    }
}

/// What the writer task is handed.
#[derive(Debug)]
pub(crate) enum Out {
    /// One encoded frame, with what decides whether it still goes.
    Frame {
        id: u64,
        /// A stream's frame (not an answer): dropped once its stream has sent its `end`.
        streamed: bool,
        end: bool,
        line: Vec<u8>,
        /// Its bytes' room in the queue, given back once it is written (or dropped).
        room: OwnedSemaphorePermit,
    },
    /// The last line to this client: nothing goes after it, and the connection is closed.
    Last(Vec<u8>),
    /// A new stream reuses `id`: its frames go again.
    Reopen(u64),
}

pub(crate) fn gone() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "the client has gone")
}

/// Queues `f` for the client, waiting while its queue is full (in frames or in bytes); `Err` once the connection is
/// gone.
pub(crate) async fn send(w: &Writer, f: &Frame) -> io::Result<()> {
    let line = codec::encode(f).map_err(io::Error::other)?;
    let size = u32::try_from(line.len()).unwrap_or(u32::MAX).min(w.budget);
    let room = Arc::clone(&w.bytes)
        .acquire_many_owned(size)
        .await
        .map_err(|_| gone())?;
    let out = Out::Frame {
        id: f.id,
        streamed: f.id != 0 && f.response.is_none(),
        end: f.end,
        line,
        room,
    };
    w.tx.send(out).await.map_err(|_| gone())
}

/// The writer task: each frame in the order queued, one write per frame. Request ids whose stream has ended get nothing
/// more: a topic's task can be part-way through a reading (several frames queued with no await between them) when its
/// stream is cancelled; without this its last frames could follow the `end`, and a client reading one line per
/// request would take one for the answer to its next request.
pub(crate) async fn write_out(
    mut out: WriteHalf,
    mut rx: mpsc::Receiver<Out>,
    bytes: Arc<Semaphore>,
) {
    let mut ended: BTreeSet<u64> = BTreeSet::new();
    while let Some(o) = rx.recv().await {
        let (line, room) = match o {
            Out::Reopen(id) => {
                ended.remove(&id);
                continue;
            }
            Out::Last(line) => {
                let _ = out.write_all(&line).await;
                break;
            }
            Out::Frame {
                id,
                streamed,
                end,
                line,
                room,
            } => {
                if streamed && ended.contains(&id) {
                    continue;
                }
                if end {
                    ended.insert(id);
                }
                (line, room)
            }
        };
        if out.write_all(&line).await.is_err() {
            break;
        }
        drop(room);
    }
    // Closing the queue (and its byte room) tells the reader and every task writing to it that the client is gone.
    rx.close();
    bytes.close();
    let _ = out.shutdown().await;
}
