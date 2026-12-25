//! The session's tasks and queue: what a request holds until it ends, and how much a client may have waiting.
#![allow(clippy::unwrap_used, clippy::panic)] // test code

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::mpsc;

/// What a task holds, and what to look at to see it let go: its connection's and the daemon's places (one each),
/// and the count of open connections its slot is in.
struct Places {
    conn: Arc<Semaphore>,
    all: Arc<Semaphore>,
    open: Arc<AtomicUsize>,
}

impl Places {
    fn new() -> Places {
        Places {
            conn: Arc::new(Semaphore::new(1)),
            all: Arc::new(Semaphore::new(1)),
            open: Arc::default(),
        }
    }

    fn take(&self) -> Held {
        Held {
            _conn: Arc::clone(&self.conn).try_acquire_owned().unwrap(),
            _all: Arc::clone(&self.all).try_acquire_owned().unwrap(),
            _open: Arc::new(Open::count(&self.open)),
            _asked: None,
        }
    }

    /// Whether every place and the slot have been given back (waiting up to 5 s for the task to end).
    async fn all_back(&self) -> bool {
        let back = async {
            let _c = Arc::clone(&self.conn).acquire_owned().await;
            let _a = Arc::clone(&self.all).acquire_owned().await;
            while self.open.load(Ordering::SeqCst) != 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(5), back)
            .await
            .is_ok()
    }
}

async fn answer_of(rx: &mut mpsc::Receiver<Out>) -> Frame {
    match rx.recv().await {
        Some(Out::Frame { line, .. }) => serde_json::from_slice(&line).unwrap(),
        other => panic!("{other:?}"),
    }
}

/// A handler that panics is answered with an error, and its places and slot are let go.
#[tokio::test]
async fn a_panicking_handler_is_answered_and_lets_its_places_go() {
    let p = Places::new();
    let (w, mut rx) = Writer::new(1 << 20);
    spawn_unary(w, p.take(), 7, || async { panic!("a bug") });
    let f = answer_of(&mut rx).await;
    assert_eq!(f.id, 7);
    let r = f.response.unwrap();
    assert!(!r.ok && r.error.contains("failed while answering"), "{r:?}");
    assert!(p.all_back().await, "a place was kept");
}

/// A stream whose task panics is ended with an error, and its map entry, places and slot go.
#[tokio::test]
async fn a_panicking_stream_is_ended_and_cleared() {
    let p = Places::new();
    let (w, mut rx) = Writer::new(1 << 20);
    let streams: Streams = Arc::default();
    let (end, _ended) = watch::channel(false);
    lock(&streams).insert(9, end);
    spawn_stream(w, Arc::clone(&streams), p.take(), 9, || async {
        panic!("a bug")
    });
    let f = answer_of(&mut rx).await;
    assert_eq!(f.id, 9);
    assert!(f.end && f.error.contains("failed while answering"), "{f:?}");
    assert!(p.all_back().await, "a place was kept");
    assert!(lock(&streams).is_empty(), "its entry was kept");
}

/// A handler that answers with an error lets its places go too.
#[tokio::test]
async fn a_failed_request_lets_its_places_go() {
    let p = Places::new();
    let (w, mut rx) = Writer::new(1 << 20);
    spawn_unary(w, p.take(), 8, || async {
        Response {
            error: "no".into(),
            ..Response::default()
        }
    });
    assert_eq!(answer_of(&mut rx).await.response.unwrap().error, "no");
    assert!(p.all_back().await, "a place was kept");
}

/// A request whose client has gone keeps its places and its connection's slot until it ends: a client that starts
/// long requests and leaves, over and over, is held to the caps.
#[tokio::test]
async fn a_request_outliving_its_client_holds_its_places_until_it_ends() {
    let p = Places::new();
    let (w, rx) = Writer::new(1 << 20);
    let (finish, finished) = tokio::sync::oneshot::channel::<()>();
    spawn_unary(w, p.take(), 1, move || async move {
        let _ = finished.await;
        Response::default()
    });
    // The client goes: nothing reads the queue any more.
    drop(rx);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        p.open.load(Ordering::SeqCst),
        1,
        "the slot went with the client"
    );
    assert!(p.conn.try_acquire().is_err() && p.all.try_acquire().is_err());
    finish.send(()).unwrap();
    assert!(
        p.all_back().await,
        "a place was kept after the request ended"
    );
}

fn frame_of(size: usize) -> Frame {
    Frame {
        id: 1,
        error: "x".repeat(size),
        ..Frame::default()
    }
}

/// The queue is held to its bytes, not just its frames: a large answer waits for room a client that does not read
/// never makes, and room comes back as frames are written; a frame larger than the whole budget still goes alone.
#[tokio::test]
async fn the_queue_is_held_to_its_bytes() {
    let (w, mut rx) = Writer::new(1000);
    send(&w, &frame_of(600)).await.unwrap();
    let second = tokio::time::timeout(Duration::from_millis(200), send(&w, &frame_of(600))).await;
    assert!(second.is_err(), "1200 bytes queued past a budget of 1000");
    // The writer takes the first and writes it: its room comes back.
    let first = rx.recv().await;
    drop(first);
    let w2 = w.clone();
    let big = tokio::spawn(async move { send(&w2, &frame_of(5000)).await });
    tokio::time::timeout(Duration::from_secs(5), send(&w, &frame_of(600)))
        .await
        .unwrap()
        .unwrap();
    drop(rx.recv().await);
    tokio::time::timeout(Duration::from_secs(5), big)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
