//! The daemon of the shared containers for the tests, each container a process with an echo behind it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::host::bring_all;
use super::recipe::{Made, Maker};
use crate::Daemon;
use crate::share::inside::{Ended, Inside};
use crate::share::{Limits, Parts, Sharing};
use doze_bind::Addressing;
use doze_config::Instance;
use doze_config::recipes::Recipes;
use doze_config::shared_image::SharedImage;
use doze_control::{Op, Request, Response, ShareAsk, ShareView};
use doze_engine::ready::{NotReady, Readied, Readiness};
use doze_engine::stack::{BoxFuture, Endpoint, PlanCtx, Planned, Planner, Shown};
use doze_module_proto::msg::run::{Plan, Process};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// It has a recipe for nothing.
#[derive(Debug)]
pub(super) struct Nothing;

impl Maker for Nothing {
    fn has(&self, _: &SharedImage) -> Result<(), String> {
        Err("no recipes".into())
    }
    fn instance(&self, _: &str, _: &SharedImage) -> Result<Instance, String> {
        Err("no recipes".into())
    }
    fn made(&self, _: &Instance, _: &Parts) -> Result<Made, String> {
        Err("no recipes".into())
    }
}

/// An engine nobody has heard of, and one that is late to be ready. Each wants a port that is free here: with a
/// well-known one, whatever on this machine looks for a server there would be the container's client.
const RECIPES: &str = r#"
recipe "echo" {
  image = asked.image
  port  = $ECHO
  per_stack {
    setup   = "make"
    remove  = "drop"
    url     = "echo://$STACK@$HOST:$PORT/$NUMBER"
    numbers = 3
  }
}
recipe "secret" {
  image = asked.image
  port  = $SECRET
  per_stack {
    setup  = "make"
    remove = "drop"
    url    = "secret://$STACK:$PASSWORD@$HOST:$PORT/$STACK"
  }
}
recipe "late" {
  image = asked.image
  port  = $LATE
  per_stack {
    setup = "make"
    url   = "late://$HOST:$PORT"
  }
}
"#;

#[derive(Debug, Default)]
pub(super) struct Seen {
    pub ran: Mutex<Vec<String>>,
    /// Making a container fails.
    pub broken: AtomicBool,
    /// Commands fail, saying the password.
    pub denies: AtomicBool,
}

impl Inside for Seen {
    fn data(&self) -> Result<String, String> {
        Ok("d1".into())
    }
    fn run(&self, command: &str, env: Vec<String>, _: Duration) -> Result<(), Ended> {
        crate::lock(&self.ran).push(format!("{command} {}", env[0]));
        if self.denies.load(Ordering::SeqCst) {
            let said = format!("denied: {}", env[1]);
            return Err(Ended::Code { code: 1, said });
        }
        Ok(())
    }
}

#[derive(Debug)]
struct Fake {
    recipes: Recipes,
    seen: Arc<Seen>,
    /// Where every container's clients are sent.
    echo: String,
}

/// A process beside the echo.
#[derive(Debug)]
struct Sleeper {
    echo: String,
    late: bool,
}

impl Planner for Sleeper {
    fn plan<'a>(&'a self, _: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        let process = Process {
            name: "echo".into(),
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
            endpoint: Endpoint {
                backend: self.echo.clone(),
            },
            restart: None,
            supervised: false,
            ready_within: Duration::from_secs(5),
        };
        Box::pin(async { Ok(planned) })
    }

    fn readiness(&self) -> Option<&dyn Readiness> {
        self.late.then_some(self)
    }
}

impl Readiness for Sleeper {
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

impl Maker for Fake {
    fn has(&self, image: &SharedImage) -> Result<(), String> {
        self.recipes.has(image)
    }
    fn instance(&self, key: &str, image: &SharedImage) -> Result<Instance, String> {
        self.recipes.container(key, image)
    }
    fn made(&self, i: &Instance, _: &Parts) -> Result<Made, String> {
        if self.seen.broken.load(Ordering::SeqCst) {
            return Err("it is broken".into());
        }
        let c = i.container().unwrap();
        Ok(Made {
            planner: Arc::new(Sleeper {
                echo: self.echo.clone(),
                late: c.image.starts_with("late"),
            }),
            container: None,
            sharing: Sharing {
                container: i.name.clone(),
                image: c.image.clone(),
                per_stack: c.per_stack.clone(),
                url: String::new(),
                inside: self.seen.clone(),
                shown: Shown::default(),
            },
        })
    }
}

/// The daemon of the shared containers over a state folder that outlives it.
pub(super) struct Shared {
    pub d: Daemon,
    pub seen: Arc<Seen>,
    pub dir: PathBuf,
}

pub(super) async fn daemon(dir: &Path) -> Shared {
    daemon_with(dir, Addressing::Off).await
}

/// [`daemon`] on a machine that gives names so.
pub(super) async fn daemon_with(dir: &Path, addressing: Addressing) -> Shared {
    served(dir, addressing, dir.join("s.sock")).await
}

/// [`daemon`], to be served at `socket`.
pub(super) async fn daemon_at(dir: &Path, socket: PathBuf) -> Shared {
    served(dir, Addressing::Off, socket).await
}

async fn served(dir: &Path, addressing: Addressing, socket: PathBuf) -> Shared {
    std::fs::create_dir_all(dir).unwrap();
    let echo = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = echo.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        while let Ok((c, _)) = echo.accept().await {
            tokio::spawn(async move {
                let (mut r, mut w) = tokio::io::split(c);
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    let config = doze_projects::shared::config(&dir.join("home"));
    let zone = crate::names::Zone::given(&dir.join("home"), "shared", addressing);
    let e = doze_engine::Engine::builder("shared", dir).build().unwrap();
    let front = Arc::new(crate::front::Front::new(&e, Arc::new(zone)));
    let catalog = Arc::new(crate::entry::catalog(&config).unwrap());
    let live = crate::live::Live::new(catalog, &config, "0.0.0", BTreeMap::new(), front);
    let seen = Arc::new(Seen::default());
    let mut recipes = RECIPES.to_owned();
    for port in ["$ECHO", "$LATE", "$SECRET"] {
        let free = doze_engine::ports::free_port().unwrap();
        recipes = recipes.replace(port, &free.to_string());
    }
    let maker = Fake {
        recipes: Recipes::read(&[("echo.hcl", &recipes)]).unwrap(),
        seen: seen.clone(),
        echo: at,
    };
    let parts = Parts::new(doze_fs::fs::RealFs, dir, Limits::default());
    let info = crate::StackInfo::default();
    let d = Daemon::at(e, BTreeMap::new(), info, socket)
        .with_live(live)
        .sharing(parts, Box::new(maker));
    bring_all(&d).await;
    Shared {
        d,
        seen,
        dir: dir.to_owned(),
    }
}

pub(super) fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dzd-host-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

impl Shared {
    pub(super) fn ask(&self, image: &str, stack: &str) -> ShareAsk {
        let dir = self.dir.join("code").join(stack);
        std::fs::create_dir_all(&dir).unwrap();
        ShareAsk {
            image: image.into(),
            stack: stack.into(),
            dir: dir.to_string_lossy().into_owned(),
            no_names: true,
            forget: false,
            ..ShareAsk::default()
        }
    }

    pub(super) async fn call(&self, op: Op, ask: ShareAsk) -> Response {
        crate::unary::answer(&self.d, &Request::share(op, ask)).await
    }

    /// Where `stack` reaches `image`, ready.
    pub(super) async fn ready(&self, image: &str, stack: &str) -> String {
        self.told(Op::ShareReady, image, stack).await.address
    }

    pub(super) async fn told(&self, op: Op, image: &str, stack: &str) -> ShareView {
        let r = self.call(op, self.ask(image, stack)).await;
        assert!(r.ok, "{image} for {stack}: {}", r.error);
        r.share.unwrap()
    }

    pub(super) fn ran(&self) -> Vec<String> {
        std::mem::take(&mut *crate::lock(&self.seen.ran))
    }

    pub(super) fn running(&self, key: &str) -> bool {
        self.d.engine().get(key).unwrap().state.running()
    }

    pub(super) async fn forget(&self, image: &str, stack: &str) -> Response {
        let ask = ShareAsk {
            forget: true,
            ..self.ask(image, stack)
        };
        self.call(Op::ShareReset, ask).await
    }

    pub(super) async fn act(&self, op: Op, on: &str) -> Response {
        crate::unary::answer(&self.d, &Request::on(op, on)).await
    }

    pub(super) fn names(&self) -> Vec<String> {
        let all = self.d.engine().snapshot();
        all.into_iter().map(|i| i.name).collect()
    }

    pub(super) fn record(&self) -> String {
        std::fs::read_to_string(self.dir.join("shares.json")).unwrap_or_default()
    }

    /// The daemon stopped, and another started from what it left.
    pub(super) async fn again(self) -> Shared {
        daemon(&self.stopped().await).await
    }

    /// The daemon stopped, with its listeners closed; what it left is in this folder.
    pub(super) async fn stopped(self) -> PathBuf {
        self.d.engine().shutdown().await;
        let front = self.d.inner.live.as_ref().unwrap().front();
        front.zone().park();
        front.close();
        // Its tasks let the listeners go a moment later.
        tokio::time::sleep(Duration::from_millis(50)).await;
        self.dir.clone()
    }

    pub(super) async fn end(self) {
        self.d.engine().shutdown().await;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(super) async fn echoes(at: &str) -> bool {
    let Ok(mut c) = TcpStream::connect(at).await else {
        return false;
    };
    let mut back = [0u8; 2];
    c.write_all(b"hi").await.is_ok() && c.read_exact(&mut back).await.is_ok()
}
