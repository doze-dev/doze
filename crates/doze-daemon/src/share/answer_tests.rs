//! The `share.` ops as a daemon answers them, its containers stood in for by processes.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::Labels;
use crate::share::inside::{Ended, Inside};
use crate::share::{Limits, Sharing};
use doze_control::Request;
use doze_engine::ready::{NotReady, Readied, Readiness};
use doze_engine::stack::{BoxFuture, Endpoint, PlanCtx, Planned, Planner, Shown};
use doze_engine::{Engine, ProcessSpec, Service};
use doze_module_proto::msg::run::{Plan, Process};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A container that writes down what is run in it.
#[derive(Debug, Default)]
struct Inner {
    ran: Mutex<Vec<String>>,
    fails: Mutex<bool>,
}

impl Inside for Inner {
    fn data(&self) -> Result<String, String> {
        Ok("d1".into())
    }

    fn run(&self, command: &str, env: Vec<String>, _: Duration) -> Result<(), Ended> {
        self.ran
            .lock()
            .unwrap()
            .push(format!("{command} {}", env[0]));
        if *self.fails.lock().unwrap() {
            let said = format!("denied: {}", env[1]);
            return Err(Ended::Code { code: 1, said });
        }
        Ok(())
    }
}

/// A container that is late to be ready.
#[derive(Debug)]
struct Late;

impl Planner for Late {
    fn plan<'a>(&'a self, _: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        let process = Process {
            name: "late".into(),
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "exec sleep 600".into()],
            env: BTreeMap::default(),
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
            endpoint: Endpoint::default(),
            restart: None,
            supervised: false,
            ready_within: Duration::from_secs(5),
        };
        Box::pin(async { Ok(planned) })
    }

    fn readiness(&self) -> Option<&dyn Readiness> {
        Some(self)
    }
}

impl Readiness for Late {
    fn wait(&self) -> BoxFuture<'_, Result<Readied, NotReady>> {
        Box::pin(async {
            Err(NotReady::Late(
                "not ready within 60 s: port 5432 does not listen".into(),
            ))
        })
    }

    fn late_now(
        &self,
        _: Option<doze_engine::ready::Late>,
    ) -> BoxFuture<'_, Option<doze_engine::ready::Late>> {
        Box::pin(std::future::pending())
    }
}

pub(in crate::share) struct Shared {
    pub(in crate::share) d: Daemon,
    inside: Arc<Inner>,
    dir: PathBuf,
}

impl Drop for Shared {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The image of the container `name`.
fn image(name: &str) -> String {
    format!("docker.io/library/{name}:1")
}

/// A shared stack with `db`, `late`, `bare` (no `per_stack`) and `shut` (`enabled = false`).
fn shared(tag: &str) -> Shared {
    let sock = std::env::temp_dir().join(format!("dzd-share-{tag}-{}.sock", std::process::id()));
    shared_at(tag, sock)
}

/// The same, to be served at `sock`.
pub(in crate::share) fn shared_at(tag: &str, sock: PathBuf) -> Shared {
    let dir = std::env::temp_dir().join(format!("dzd-share-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let process = |name: &str| {
        let spec = ProcessSpec::new(["/bin/sh", "-c", "exec sleep 600"], &dir);
        Service::process(name, spec)
    };
    let e = Engine::builder("shared", &dir)
        .service(process("db"))
        .service(process("bare"))
        .service(process("shut"))
        .service(process("plain"))
        .service(Service::planned("late", Arc::new(Late)))
        .build()
        .unwrap();
    let inside = Arc::new(Inner::default());
    let per_stack = doze_config::per_stack::PerStack {
        setup: Some("make".into()),
        remove: Some("drop".into()),
        url: "db://$STACK:$PASSWORD@$HOST:$PORT/$NUMBER".into(),
        numbers: Some(15),
    };
    let sharing = |name: &str, per_stack| Sharing {
        container: name.into(),
        image: image(name),
        per_stack,
        url: "db://$HOST:$PORT/all".into(),
        inside: inside.clone(),
        shown: Shown::default(),
    };
    let all = vec![
        sharing("db", Some(per_stack.clone())),
        sharing("late", Some(per_stack.clone())),
        sharing("shut", Some(per_stack)),
        sharing("bare", None),
    ];
    let label = |name: &str| {
        let l = Labels {
            domain: format!("{name}.shared.doze"),
            endpoint: "127.0.7.1:5432".into(),
            localhost: "127.0.0.1:5432".into(),
            paused: name == "shut",
            ..Labels::default()
        };
        (name.to_owned(), l)
    };
    let labels = ["db", "late", "shut", "bare", "plain"].map(label).into();
    let parts = Parts::new(
        doze_fs::fs::RealFs,
        &dir,
        std::path::Path::new("/h/shared"),
        all,
        Limits::default(),
    );
    let d = Daemon::at(e, labels, crate::StackInfo::default(), sock).with_parts(Some(parts));
    Shared { d, inside, dir }
}

impl Shared {
    fn ask(&self, name: &str, stack: &str) -> ShareAsk {
        let dir = self.dir.join(stack);
        std::fs::create_dir_all(&dir).unwrap();
        ShareAsk {
            image: image(name),
            stack: stack.into(),
            dir: dir.to_string_lossy().into_owned(),
            ..ShareAsk::default()
        }
    }

    async fn call(&self, op: Op, ask: ShareAsk) -> Response {
        crate::unary::answer(&self.d, &Request::share(op, ask)).await
    }

    async fn told(&self, op: Op, container: &str, stack: &str) -> ShareView {
        let r = self.call(op, self.ask(container, stack)).await;
        assert!(r.ok, "{r:?}");
        r.share.unwrap()
    }

    pub(in crate::share) fn fail(&self, fails: bool) {
        *self.inside.fails.lock().unwrap() = fails;
    }

    pub(in crate::share) fn socket(&self) -> &std::path::Path {
        &self.d.inner.socket
    }

    pub(in crate::share) fn ran(&self) -> Vec<String> {
        std::mem::take(&mut *self.inside.ran.lock().unwrap())
    }

    pub(in crate::share) fn running(&self, name: &str) -> bool {
        self.d.engine().get(name).unwrap().state.running()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_join_wakes_nothing_and_ready_makes_the_part() {
    let s = shared("join");
    let joined = s.told(Op::ShareJoin, "db", "shop").await;
    assert_eq!(joined.address, "db.shared.doze:5432");
    assert!(joined.url.starts_with("db://shop:") && joined.url.ends_with("@db.shared.doze:5432/1"));
    assert_eq!(joined.made, "");
    assert!(!s.running("db"));
    let ready = s.told(Op::ShareReady, "db", "shop").await;
    assert!(s.running("db"));
    assert_eq!(ready.url, joined.url);
    assert!(!ready.made.is_empty());
    assert_eq!(s.ran(), ["make STACK=shop"]);
    // Nothing holds it once the answer is given.
    assert_eq!(s.d.engine().get("db").unwrap().conns, 0);
    // With names off it is told where the loopback address is.
    let ask = ShareAsk {
        no_names: true,
        ..s.ask("db", "shop")
    };
    let told = s.call(Op::ShareJoin, ask).await.share.unwrap();
    assert_eq!(told.address, "127.0.0.1:5432");
    assert!(told.url.contains("@127.0.0.1:5432/1"));
    // The image spelled another way is the same container.
    let ask = ShareAsk {
        image: "db:1".into(),
        ..s.ask("db", "shop")
    };
    let told = s.call(Op::ShareJoin, ask).await.share.unwrap();
    assert_eq!(told.url, joined.url);
    // One without `per_stack` is reached as everybody reaches it.
    let bare = s.told(Op::ShareReady, "bare", "shop").await;
    assert_eq!(bare.url, "db://bare.shared.doze:5432/all");
    assert!(!bare.made.is_empty());
    s.d.engine().shutdown().await;
}

/// What a password must never be in: the status everybody may ask for, the journal, an error.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn everybody_sees_who_uses_it_and_nobody_the_password() {
    let s = shared("seen");
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut heard = s.d.engine().events();
    let keep = events.clone();
    let listening = tokio::spawn(async move {
        while let Ok(e) = heard.recv().await {
            keep.lock().unwrap().push(e);
        }
    });
    let shop = s.told(Op::ShareReady, "db", "shop").await;
    *s.inside.fails.lock().unwrap() = true;
    let r = s.call(Op::ShareReady, s.ask("db", "blog")).await;
    assert!(!r.ok);
    assert!(
        r.error
            .contains("its setup ended with code 1: denied: PASSWORD=***"),
        "{}",
        r.error
    );
    let status = crate::unary::answer(&s.d, &Request::op(Op::Status)).await;
    let db = status.instances.iter().find(|i| i.name == "db").unwrap();
    let used: Vec<_> = db
        .used_by
        .iter()
        .map(|u| (u.stack.as_str(), u.made))
        .collect();
    assert_eq!(used, [("shop", true), ("blog", false)]);
    assert_eq!(db.used_by[1].why, r.error);
    let password = |url: &str| url.split(['@', ':']).nth(2).unwrap().to_owned();
    let blog = s.told(Op::ShareJoin, "db", "blog").await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let events = events.lock().unwrap().clone();
    let kinds: Vec<_> = events
        .iter()
        .filter(|e| e.kind.as_str().starts_with("share."))
        .map(|e| (e.kind.as_str(), e.detail.split(':').next().unwrap()))
        .collect();
    assert_eq!(kinds, [("share.made", "shop"), ("share.failed", "blog")]);
    for url in [&shop.url, &blog.url] {
        let secret = password(url);
        assert_eq!(secret.len(), 32);
        for said in [
            serde_json::to_string(&status).unwrap(),
            format!("{events:?}"),
            format!("{shop:?} {r:?} {:?}", s.d),
        ] {
            assert!(!said.contains(&secret), "{said}");
        }
    }
    listening.abort();
    s.d.engine().shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_is_the_askers_own_and_another_works_on() {
    let s = shared("reset");
    let shop = s.told(Op::ShareReady, "db", "shop").await;
    let blog = s.told(Op::ShareReady, "db", "blog").await;
    s.d.engine().stop("db", Cause::Command).await.unwrap();
    s.ran();
    let again = s.told(Op::ShareReset, "db", "shop").await;
    assert_ne!(again.made, shop.made);
    assert_eq!(again.url, shop.url);
    assert_eq!(s.ran(), ["drop STACK=shop", "make STACK=shop"]);
    // Another folder that says it is shop.
    let ask = ShareAsk {
        dir: s.ask("db", "blog").dir,
        ..s.ask("db", "shop")
    };
    let r = s.call(Op::ShareReset, ask).await;
    assert!(
        r.error.contains("already keeps data for a stack called"),
        "{}",
        r.error
    );
    let r = s.call(Op::ShareReset, s.ask("db", "wiki")).await;
    assert_eq!(r.error, "wiki has nothing in the shared db");
    let r = s.call(Op::ShareReset, s.ask("bare", "shop")).await;
    assert!(!r.ok);
    assert!(s.ran().is_empty());
    let ask = ShareAsk {
        forget: true,
        ..s.ask("db", "shop")
    };
    let gone = s.call(Op::ShareReset, ask).await.share.unwrap();
    assert_eq!((gone.url.as_str(), gone.made.as_str()), ("", ""));
    assert_eq!(s.ran(), ["drop STACK=shop"]);
    assert_eq!(s.told(Op::ShareReady, "db", "blog").await, blog);
    s.d.engine().shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_is_late_leaves_the_part_wanted() {
    let s = shared("late");
    let r = s.call(Op::ShareReady, s.ask("late", "shop")).await;
    assert_eq!(r.code, fault::STARTING, "{}", r.error);
    assert!(r.error.contains("port 5432 does not listen"), "{}", r.error);
    assert!(s.running("late") && s.ran().is_empty());
    let used = s.d.inner.parts.as_ref().unwrap().used_by("late");
    assert_eq!((used[0].made, used[0].why.as_str()), (false, ""));
    // Its address is known all the same.
    assert!(
        s.told(Op::ShareJoin, "late", "shop")
            .await
            .url
            .contains("late.shared.doze")
    );
    s.d.engine().shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_it_cannot_give_is_refused_with_its_kind() {
    let s = shared("refused");
    let refused = |r: Response, code: &str, says: &str| {
        assert!(!r.ok && r.share.is_none());
        assert_eq!(r.code, code, "{}", r.error);
        assert!(r.error.contains(says), "{}", r.error);
    };
    // Not in the file, or there and no container.
    for name in ["mysql", "plain", ""] {
        let r = s.call(Op::ShareJoin, s.ask(name, "shop")).await;
        refused(r, fault::NOT_FOUND, "there is no shared container");
    }
    s.told(Op::ShareJoin, "shut", "shop").await;
    for op in [Op::ShareReady, Op::ShareReset] {
        refused(
            s.call(op, s.ask("shut", "shop")).await,
            fault::OFF,
            "enabled = false",
        );
    }
    s.told(Op::ShareReady, "db", "shop").await;
    s.d.engine().set_off("db", true).await.unwrap();
    s.ran();
    for op in [Op::ShareReady, Op::ShareReset] {
        refused(
            s.call(op, s.ask("db", "shop")).await,
            fault::OFF,
            "db is off",
        );
    }
    s.told(Op::ShareJoin, "db", "shop").await;
    assert!(!s.running("db") && s.ran().is_empty());
    // Asked by a program that does not say who it is; asked of a stack that is not the shared one.
    let r = crate::unary::answer(&s.d, &Request::op(Op::ShareJoin)).await;
    refused(r, fault::USAGE, "who asks");
    let own = Daemon::at(
        s.d.engine().clone(),
        BTreeMap::new(),
        crate::StackInfo::default(),
        s.dir.join("own.sock"),
    );
    let r = crate::unary::answer(&own, &Request::share(Op::ShareJoin, s.ask("db", "shop"))).await;
    refused(r, fault::USAGE, "shares nothing");
    s.d.engine().shutdown().await;
}
