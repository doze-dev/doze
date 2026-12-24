//! `share.stop` against real connections: it says yes to a newer doze alone, and never while somebody is served.
#![allow(clippy::unwrap_used)]

use super::*;
use crate::front::{Front, Fronted};
use crate::names::Zone;
use crate::share::{Limits, Parts};
use doze_control::{Op, Request};
use doze_engine::stack::{BoxFuture, Endpoint, PlanCtx, Planned, Planner};
use doze_engine::{Engine, Service};
use doze_module_proto::msg::instance::Address;
use doze_module_proto::msg::run::{Plan, Process};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A process, and an echo elsewhere that its clients are sent to.
#[derive(Debug)]
struct Echo(String);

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
        Box::pin(async { Ok(planned) })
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
        .service(Service::planned("db", Arc::new(Echo(backend.clone()))))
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
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let front = Front::new(&e, Arc::new(zone));
    let fronted = Fronted {
        name: "db".into(),
        decl: doze_bind::Decl {
            name: "db".into(),
            port: Some(port),
            routes: false,
            listeners: Vec::new(),
            default_port: 0,
        },
        app: true,
        localhost: false,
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
    let shared = Path::new("/h/shared");
    let parts = Parts::new(
        doze_fs::fs::RealFs,
        &dir,
        shared,
        Vec::new(),
        Limits::default(),
    );
    let at = front.endpoint("db").unwrap();
    Served {
        d: d.with_parts(Some(parts)),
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
