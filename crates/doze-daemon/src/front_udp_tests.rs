//! The UDP relay against a real echo server on loopback, with a backend that counts its wakes and holds.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;
use std::sync::atomic::AtomicBool;

/// An echo server on loopback; its address.
async fn echo() -> SocketAddr {
    let s = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let at = s.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = vec![0u8; MAX_DATAGRAM];
        while let Ok((n, from)) = s.recv_from(&mut buf).await {
            let _ = s.send_to(&buf[..n], from).await;
        }
    });
    at
}

#[derive(Default)]
struct Fake {
    to: Mutex<String>,
    wakes: AtomicUsize,
    holds: Arc<AtomicUsize>,
    slow: Duration,
    fail: AtomicBool,
    door: Door,
}

struct Held(Arc<AtomicUsize>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Backend for Fake {
    fn wake<'a>(&'a self, _: &'a mut Pass) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            self.wakes.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(self.slow).await;
            (!self.fail.load(Ordering::SeqCst)).then(|| crate::lock(&self.to).clone())
        })
    }
    fn door(&self) -> &Door {
        &self.door
    }
    fn hold(&self) -> Box<dyn Send> {
        self.holds.fetch_add(1, Ordering::SeqCst);
        Box::new(Held(self.holds.clone()))
    }
}

/// A relay in front of `fake`; its address and its sessions.
async fn front(fake: Arc<Fake>, limits: Limits) -> SocketAddr {
    let s = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let at = s.local_addr().unwrap();
    tokio::spawn(relay(s, fake, limits));
    at
}

async fn client(to: SocketAddr) -> UdpSocket {
    let c = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    c.connect(to).await.unwrap();
    c
}

async fn answer(c: &UdpSocket) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; MAX_DATAGRAM];
    let n = tokio::time::timeout(Duration::from_secs(2), c.recv(&mut buf))
        .await
        .ok()?
        .ok()?;
    Some(buf[..n].to_vec())
}

async fn fake(slow: Duration) -> Arc<Fake> {
    let f = Fake {
        slow,
        ..Fake::default()
    };
    *crate::lock(&f.to) = echo().await.to_string();
    Arc::new(f)
}

#[tokio::test]
async fn what_arrives_while_it_wakes_is_held_and_passed_on_in_order() {
    let f = fake(Duration::from_millis(200)).await;
    let at = front(f.clone(), Limits::default()).await;
    let c = client(at).await;
    for i in 0..5u8 {
        c.send(&[i; 3]).await.unwrap();
    }
    for i in 0..5u8 {
        assert_eq!(answer(&c).await, Some(vec![i; 3]), "datagram {i}");
    }
    assert_eq!(
        f.wakes.load(Ordering::SeqCst),
        1,
        "one wake for the session"
    );
    assert_eq!(
        f.holds.load(Ordering::SeqCst),
        1,
        "the session holds it awake"
    );
}

#[tokio::test]
async fn each_client_is_its_own_session_and_gets_its_own_answers() {
    let f = fake(Duration::ZERO).await;
    let at = front(f.clone(), Limits::default()).await;
    let (a, b) = (client(at).await, client(at).await);
    a.send(b"from a").await.unwrap();
    b.send(b"from b").await.unwrap();
    assert_eq!(answer(&a).await.as_deref(), Some(&b"from a"[..]));
    assert_eq!(answer(&b).await.as_deref(), Some(&b"from b"[..]));
    assert_eq!(f.holds.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_large_datagram_goes_through_whole() {
    let f = fake(Duration::ZERO).await;
    let at = front(f, Limits::default()).await;
    let c = client(at).await;
    let big: Vec<u8> = (0..9_000u32).map(|i| (i % 251) as u8).collect();
    c.send(&big).await.unwrap();
    assert_eq!(answer(&c).await, Some(big));
}

#[tokio::test]
async fn a_wake_that_fails_drops_the_session_and_the_next_datagram_tries_again() {
    let f = fake(Duration::ZERO).await;
    f.fail.store(true, Ordering::SeqCst);
    let at = front(f.clone(), Limits::default()).await;
    let c = client(at).await;
    c.send(b"lost").await.unwrap();
    assert_eq!(answer(&c).await, None);
    f.fail.store(false, Ordering::SeqCst);
    c.send(b"again").await.unwrap();
    assert_eq!(answer(&c).await.as_deref(), Some(&b"again"[..]));
    assert_eq!(f.wakes.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn an_idle_session_ends_and_lets_the_instance_sleep() {
    let f = fake(Duration::ZERO).await;
    let limits = Limits::default();
    let at = front(f.clone(), limits).await;
    let c = client(at).await;
    c.send(b"once").await.unwrap();
    assert!(answer(&c).await.is_some());
    assert_eq!(f.holds.load(Ordering::SeqCst), 1);
    // The clock jumps over the quiet time. A short limit would run while an answer is on its way too, and a machine that
    // stands still for a moment would end the session before it.
    tokio::time::pause();
    tokio::time::sleep(limits.idle - Duration::from_secs(1)).await;
    assert_eq!(f.holds.load(Ordering::SeqCst), 1, "not idle yet");
    tokio::time::sleep(Duration::from_secs(2)).await;
    tokio::time::resume();
    assert_eq!(f.holds.load(Ordering::SeqCst), 0, "no holder once idle");
    c.send(b"later").await.unwrap();
    assert!(answer(&c).await.is_some(), "a new session after");
    assert_eq!(f.wakes.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn past_the_session_bound_the_longest_quiet_one_goes() {
    let f = fake(Duration::ZERO).await;
    let limits = Limits {
        sessions: 2,
        ..Limits::default()
    };
    let at = front(f.clone(), limits).await;
    let (a, b, c) = (client(at).await, client(at).await, client(at).await);
    for s in [&a, &b] {
        s.send(b"x").await.unwrap();
        assert!(answer(s).await.is_some());
    }
    c.send(b"x").await.unwrap();
    assert!(answer(&c).await.is_some());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(f.holds.load(Ordering::SeqCst), 2, "a's session went");
}

#[test]
fn held_datagrams_are_bounded_by_count_and_bytes() {
    let (tx, mut rx) = mpsc::channel(2);
    let s = Session {
        tx,
        queued: Arc::new(AtomicUsize::new(0)),
        seen: Instant::now(),
        id: 1,
    };
    offer(&s, vec![0; 100], 250);
    offer(&s, vec![0; 100], 250);
    offer(&s, vec![0; 10], 250); // the queue holds two
    assert_eq!(s.queued.load(Ordering::SeqCst), 200);
    let _ = rx.try_recv();
    s.queued.fetch_sub(100, Ordering::SeqCst);
    offer(&s, vec![0; 200], 250); // 100 + 200 passes 250 bytes
    assert_eq!(s.queued.load(Ordering::SeqCst), 100);
    offer(&s, vec![0; 150], 250);
    assert_eq!(s.queued.load(Ordering::SeqCst), 250);
}

/// A daemon that ends when nobody uses it cuts no session off, and begins none once it is about to end.
#[tokio::test]
async fn a_session_is_inside_from_its_first_datagram_to_its_end() {
    let f = fake(Duration::from_millis(300)).await;
    let limits = Limits {
        idle: Duration::from_millis(300),
        ..Limits::default()
    };
    let at = front(f.clone(), limits).await;
    let c = client(at).await;
    c.send(b"first").await.unwrap();
    while f.wakes.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!f.door.shut_if_empty(|| true), "it still wakes");
    assert_eq!(answer(&c).await.unwrap(), b"first");
    let from = Instant::now();
    while !f.door.shut_if_empty(|| true) {
        assert!(from.elapsed() < Duration::from_secs(5), "it never ends");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    c.send(b"late").await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(f.wakes.load(Ordering::SeqCst), 1);
}
