//! An instance whose port belongs to another engine (a container's, which that engine publishes): its process never binds
//! the port, so one that ends while it starts has not lost it to anybody, and is not started again on the same port.
#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use doze_engine::ready::{Late, NotReady, Readied, Readiness};
use doze_engine::stack::{BoxFuture, Endpoint};
use doze_engine::{Cause, Engine, PlanCtx, Planned, Planner, Service};
use doze_module_proto::msg::run::{Plan, Process, Ready};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// Plans a process that ends at once, given `port`.
#[derive(Debug)]
struct Ends {
    port: u16,
    owned: bool,
    planned: AtomicU32,
}

impl Planner for Ends {
    fn plan<'a>(&'a self, _ctx: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        self.planned.fetch_add(1, Ordering::SeqCst);
        let ends = if cfg!(windows) {
            ("cmd", ["/C", "exit 3"])
        } else {
            ("/bin/sh", ["-c", "exit 3"])
        };
        let process = Process {
            name: "db".into(),
            program: ends.0.into(),
            args: ends.1.map(str::to_owned).to_vec(),
            env: std::collections::BTreeMap::new(),
            dir: None,
            after: Vec::new(),
            ready: Some(Ready::Tcp("127.0.0.1:1".into())),
            hooks: Vec::new(),
            stop: None,
            stop_grace_ms: None,
            notify: false,
        };
        let planned = Planned {
            plan: Plan {
                processes: vec![process],
            },
            endpoint: Endpoint {
                backend: format!("127.0.0.1:{}", self.port),
            },
            restart: None,
            supervised: false,
            ready_within: Duration::from_secs(5),
        };
        Box::pin(async { Ok(planned) })
    }

    fn readiness(&self) -> Option<&dyn Readiness> {
        self.owned.then_some(self as &dyn Readiness)
    }
}

impl Readiness for Ends {
    fn wait(&self) -> BoxFuture<'_, Result<Readied, NotReady>> {
        Box::pin(std::future::pending())
    }

    fn late_now(&self, _known: Option<Late>) -> BoxFuture<'_, Option<Late>> {
        Box::pin(std::future::pending())
    }
}

/// How many times one start was planned while somebody else holds its port.
async fn starts(owned: bool) -> u32 {
    let d = Dir::new(if owned { "port-owned" } else { "port-lost" });
    let port = doze_engine::ports::free_port().unwrap();
    let _holder = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let ends = Arc::new(Ends {
        port,
        owned,
        planned: AtomicU32::new(0),
    });
    let e = Engine::builder("t", d.path())
        .service(Service::planned("db", ends.clone()))
        .build()
        .unwrap();
    assert!(e.wake("db", Cause::Command).await.is_err());
    e.shutdown().await;
    ends.planned.load(Ordering::SeqCst)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_port_that_another_engine_holds_for_it_is_not_lost() {
    assert_eq!(starts(true).await, 1);
    assert!(
        starts(false).await > 1,
        "one that binds it itself is given another"
    );
}
