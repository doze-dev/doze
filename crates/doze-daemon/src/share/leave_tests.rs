//! `share.stop` against real connections: it says yes to a newer doze alone, and never while somebody is served.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::front::{Front, Fronted};
use crate::names::Zone;
use crate::share::{Limits, Shares};
use doze_control::{Op, Request};
use doze_engine::stack::{BoxFuture, Endpoint, PlanCtx, Planned, Planner};
use doze_engine::{Engine, Service};
use doze_module_proto::msg::instance::Address;
use doze_module_proto::msg::run::{Plan, Process};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A process that takes so long to be planned, and an echo elsewhere that its clients are sent to.
#[derive(Debug)]
struct Echo(String, Duration);

impl Planner for Echo {
    fn plan<'a>(&'a self, _: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        let process = Process {
            name: "db".into(),
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "exec sleep 600".into()],
            env: Default::default(),
            dir: None,
            after: Vec::new(),
            ready: None,
            hooks: Vec::new(),
            stop: None,
            stop_grace_ms: Some(1000),
            notify: false,
        };
        let planned = Planned {
            plan: Plan {
                processes: vec![process],
            },
            endpoint: Endpoint {
                backend: self.0.clone(),
            },
            restart: None,
            supervised: false,
            ready_within: Duration::from_secs(5),
        };
        Box::pin(async {
            tokio::time::sleep(self.1).await;
            Ok(planned)
        })
    }
}

/// A wake that takes a moment to be decided: a connection is let in long before it is counted on the container.
struct Slow;

impl crate::front::Targets for Slow {
    fn listener(&self, _: &str, _: &str) -> Option<String> {
        None
    }
    fn wire<'a>(
        &'a self,
        _: &'a str,
    ) -> doze_module_host::BoxFuture<'a, Option<crate::front::Wire>> {
        Box::pin(async { None })
    }
    fn align<'a>(&'a self, _: &'a str) -> doze_module_host::BoxFuture<'a, ()> {
        Box::pin(tokio::time::sleep(Duration::from_millis(1)))
    }
}

fn build(version: &str) -> Build {
    Build {
        version: version.into(),
        protocol: 2,
        ..Build::default()
    }
}

struct Served {
    d: Daemon,
    at: String,
    dir: PathBuf,
    _front: Front,
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The daemon of the shared containers, doze v0.3.0, with `db` behind its front.
async fn served(tag: &str) -> Served {
    served_after(tag, Duration::ZERO).await
}

/// The same, with a `db` that takes so long to be planned.
async fn served_after(tag: &str, planned: Duration) -> Served {
    let dir = std::env::temp_dir().join(format!("dzd-leave-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let echo = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let backend = echo.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        while let Ok((c, _)) = echo.accept().await {
            tokio::spawn(async move {
                let (mut r, mut w) = tokio::io::split(c);
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    let e = Engine::builder("shared", &dir)
        .service(Service::planned(
            "db",
            Arc::new(Echo(backend.clone(), planned)),
        ))
        .build()
        .unwrap();
    let mut cfg = doze_config::Config {
        home: dir.join("home").to_string_lossy().into_owned(),
        dir: dir.to_string_lossy().into_owned(),
        path: dir.join("doze.hcl").to_string_lossy().into_owned(),
        stack_name: "leaving".into(),
        ..Default::default()
    };
    cfg.defaults.names = false;
    let zone = Zone::for_config(&cfg).unwrap();
    // One that the system gives nobody by itself: a program or test that still tries a port it once had would be a client.
    let port = doze_engine::ports::free_port().unwrap();
    let front = Front::new(&e, Arc::new(zone));
    let fronted = Fronted {
        name: "db".into(),
        decl: doze_bind::Decl {
            name: "db".into(),
            port: Some(port),
            routes: false,
            listeners: Vec::new(),
            default_port: 0,
            page: None,
            written: false,
        },
        app: true,
        localhost: Default::default(),
        domains: Vec::new(),
        cert: String::new(),
        key: String::new(),
        main_backend: Address::Tcp(backend),
    };
    front.set_targets(Arc::new(Slow));
    front.add(&fronted, &dir.join("run")).await.unwrap();
    let info = crate::StackInfo {
        build: build("v0.3.0"),
        ..crate::StackInfo::default()
    };
    let mut d = Daemon::at(e.clone(), Default::default(), info, dir.join("s.sock"));
    Arc::get_mut(&mut d.inner).unwrap().door = front.door().clone();
    let shares = Shares::new(doze_fs::fs::RealFs, &dir, Limits::default());
    let at = front.endpoint("db").unwrap();
    Served {
        d: d.sharing(shares, Box::new(crate::share::fake::Nothing)),
        at,
        dir,
        _front: front,
    }
}

async fn ask(d: &Daemon, version: &str) -> Response {
    crate::unary::answer(d, &Request::share_stop(&build(version))).await
}

/// One word there and back; `false`: the connection ended first.
async fn echoes(c: &mut TcpStream) -> bool {
    let mut back = [0u8; 2];
    c.write_all(b"hi").await.is_ok() && c.read_exact(&mut back).await.is_ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_newer_doze_is_heard_and_only_when_nobody_is_connected() {
    let s = served("who").await;
    for not_newer in ["v0.2.9", "v0.3.0", "dev"] {
        let r = ask(&s.d, not_newer).await;
        assert_eq!(r.code, fault::NOT_NEWER, "{not_newer}: {}", r.error);
    }
    let r = crate::unary::answer(&s.d, &Request::op(Op::ShareStop)).await;
    assert_eq!(r.code, fault::USAGE);
    let mut client = TcpStream::connect(&s.at).await.unwrap();
    assert!(echoes(&mut client).await);
    let r = ask(&s.d, "v0.4.0").await;
    assert_eq!(r.code, fault::IN_USE);
    assert!(r.error.ends_with("1 connection is open"), "{}", r.error);
    assert!(echoes(&mut client).await, "a no changes nothing");
    drop(client);
    // Work for a project is use as well.
    let work = s.d.inner.door.enter();
    for _ in 0..200 {
        if s.d.engine().get("db").unwrap().conns == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let r = ask(&s.d, "v0.4.0").await;
    assert_eq!(r.code, fault::IN_USE, "{}", r.error);
    drop(work);
    for _ in 0..200 {
        if ask(&s.d, "v0.4.0").await.ok {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Two projects ask: the second is told the same.
    assert!(ask(&s.d, "v0.4.0").await.ok);
    let r = crate::unary::answer(&s.d, &Request::op(Op::Restart)).await;
    assert_eq!(r.code, fault::LEAVING);
    assert!(
        crate::unary::answer(&s.d, &Request::op(Op::Status))
            .await
            .ok
    );
    tokio::time::timeout(Duration::from_secs(5), s.d.left())
        .await
        .unwrap();
    s.d.engine().shutdown().await;
}

/// Clients that come and go without a pause while the stop is asked for again and again: once it says yes nobody is in
/// the middle of anything, and nobody is served after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_connects_in_the_same_instant_is_served_whole_or_not_at_all() {
    for round in 0..25u64 {
        let s = served(&format!("race{round}")).await;
        s.d.engine()
            .wake("db", doze_engine::Cause::Command)
            .await
            .unwrap();
        let ends = Arc::new(AtomicBool::new(false));
        let words = Arc::new(AtomicU64::new(0));
        let clients: Vec<_> = (0..3u64)
            .map(|i| {
                let (at, ends, words) = (s.at.clone(), ends.clone(), words.clone());
                tokio::spawn(async move {
                    loop {
                        let Ok(mut c) = TcpStream::connect(&at).await else {
                            return;
                        };
                        if !echoes(&mut c).await {
                            return;
                        }
                        // It is still connected, so nobody can have been told yes.
                        assert!(!ends.load(Ordering::SeqCst), "served after the yes");
                        words.fetch_add(1, Ordering::SeqCst);
                        for _ in 0..3 {
                            tokio::time::sleep(Duration::from_micros(100 * i)).await;
                            assert!(echoes(&mut c).await, "cut off in the middle");
                        }
                        assert!(!ends.load(Ordering::SeqCst), "a yes in the middle");
                        drop(c);
                        tokio::time::sleep(Duration::from_micros(300 * i)).await;
                    }
                })
            })
            .collect();
        let asking = async {
            // Among clients that are at it already, at another moment of theirs each round.
            while words.load(Ordering::SeqCst) < 5 + round {
                tokio::time::sleep(Duration::from_micros(50)).await;
            }
            while !ask(&s.d, "v0.4.0").await.ok {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), asking)
            .await
            .unwrap();
        ends.store(true, Ordering::SeqCst);
        for c in clients {
            c.await.unwrap();
        }
        assert!(s.d.engine().snapshot().iter().all(|i| i.conns == 0));
        s.d.engine().shutdown().await;
    }
}

/// What the daemon says on `c` until it closes it.
async fn heard(c: &mut doze_os::local_async::ReadHalf) -> Vec<doze_control::Frame> {
    let (mut frames, mut said) = (doze_control::codec::Decoder::new(), Vec::new());
    let mut buf = [0u8; 4096];
    loop {
        match c.read(&mut buf).await {
            Ok(0) | Err(_) => return said,
            Ok(n) => frames.push(&buf[..n]),
        }
        while let Some(f) = frames.next_frame().unwrap() {
            said.push(f);
        }
    }
}

/// It ends with a request under way: that one is answered, then it says on every connection that it leaves, and what
/// came after that was never begun.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn its_last_word_comes_after_every_answer_and_nothing_is_begun_after_it() {
    let s = served_after("word", Duration::from_millis(500)).await;
    let serving = s.d.serve().unwrap();
    let say = |r: Request| doze_control::codec::encode(&r).unwrap();
    let wake = |id| Request {
        id,
        ..Request::on(Op::Wake, "db")
    };
    let sock = s.d.socket().to_path_buf();
    let (mut asks, mut to) = doze_os::local_async::connect(&sock).await.unwrap();
    to.write_all(&say(Request::hello("asks"))).await.unwrap();
    to.write_all(&say(wake(1))).await.unwrap();
    let (mut silent, _open) = doze_os::local_async::connect(&sock).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    s.d.closes();
    serving.stop();
    let ends = tokio::spawn({
        let d = s.d.clone();
        async move { d.last_words().await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!ends.is_finished(), "it does not wait for its answer");
    to.write_all(&say(wake(2))).await.unwrap();
    let said = heard(&mut asks).await;
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(said[0].hello.is_some());
    assert!(said[1].id == 1 && said[1].response.as_ref().unwrap().ok);
    assert_eq!(said[2], doze_control::Frame::leaving(LEAVING));
    // One that had not said hello yet is told as well.
    assert_eq!(
        heard(&mut silent).await,
        [doze_control::Frame::leaving(LEAVING)]
    );
    ends.await.unwrap();
    s.d.engine().shutdown().await;
}
