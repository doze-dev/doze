//! The daemon of the shared containers for the tests, each container a process with an echo behind it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::host::bring_all;
use super::maker::{Made, Maker};
use super::shares::Data;
use crate::Daemon;
use crate::container::ContainerPlanner;
use crate::share::{Limits, Shares};
use doze_bind::Addressing;
use doze_config::Instance;
use doze_control::{InstanceView, Op, Request, Response, ShareAsk, ShareProject, ShareView};
use doze_engine::ready::{NotReady, Readied, Readiness};
use doze_engine::stack::{BoxFuture, Endpoint, PlanCtx, Planned, Planner};
use doze_module_proto::msg::run::{Plan, Process};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

/// It makes nothing.
#[derive(Debug)]
pub(crate) struct Nothing;

impl Maker for Nothing {
    fn made(&self, _: &Instance, _: &Shares) -> Result<Made, String> {
        Err("nothing".into())
    }
}

#[derive(Debug, Default)]
pub(crate) struct Seen {
    /// Making a container fails.
    pub broken: AtomicBool,
    /// It does not say which data it has.
    pub deaf: AtomicBool,
    /// What starts is not ready in its time, and is ready as soon as this is no more so.
    pub late: AtomicBool,
    /// The machine does not lead `.doze` names here.
    pub lost: AtomicBool,
    /// The containers engine has the containers: a scripted one, where [`Shared::home`] says. A process is still what runs.
    pub contained: AtomicBool,
    /// How many times each volume was made again.
    pub volumes: Mutex<BTreeMap<String, u64>>,
}

impl Seen {
    /// The volumes of `name` are deleted, and made again empty.
    pub(crate) fn emptied(&self, name: &str) {
        let start = format!("{name}/");
        for (volume, n) in crate::lock(&self.volumes).iter_mut() {
            *n += u64::from(volume.starts_with(&start));
        }
    }
}

/// What is in the volumes.
#[derive(Debug)]
struct In {
    volumes: Vec<String>,
    seen: Arc<Seen>,
}

impl Data for In {
    fn data(&self) -> Result<String, String> {
        if self.seen.deaf.load(Ordering::SeqCst) {
            return Err("the engine does not answer".into());
        }
        let mut all = crate::lock(&self.seen.volumes);
        let of = |v: &String| format!("{v}:{}", all.entry(v.clone()).or_default());
        let data: Vec<String> = self.volumes.iter().map(of).collect();
        Ok(data.join("+"))
    }
}

#[derive(Debug)]
struct Fake {
    seen: Arc<Seen>,
    home: PathBuf,
    /// Where every container's clients are sent.
    echo: String,
}

/// A process beside the echo.
#[derive(Debug)]
struct Sleeper {
    echo: String,
    late: bool,
    /// It, in the containers engine.
    there: Option<Arc<ContainerPlanner>>,
    name: String,
    shares: Shares,
    holds: Arc<In>,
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
        // Other volumes are another container.
        if let Ok(id) = self.holds.data() {
            self.shares.starts(&self.name, id);
        }
        Box::pin(async { Ok(planned) })
    }

    fn before_serving(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.shares.started(&self.name))
    }

    fn blocked(&self) -> Option<String> {
        self.there.as_ref()?.blocked()
    }

    fn readiness(&self) -> Option<&dyn Readiness> {
        let late = self.late || self.holds.seen.late.load(Ordering::SeqCst);
        late.then_some(self)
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
        Box::pin(async {
            while self.late || self.holds.seen.late.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            None
        })
    }
}

impl Maker for Fake {
    fn made(&self, i: &Instance, shares: &Shares) -> Result<Made, String> {
        if self.seen.broken.load(Ordering::SeqCst) {
            return Err("it is broken".into());
        }
        let c = i.container().unwrap();
        let volume = |v: &doze_config::model::Volume| format!("{}/{}", i.name, v.name);
        let contained = self.seen.contained.load(Ordering::SeqCst);
        let there = contained.then(|| in_engine(&self.home, i));
        let holds = Arc::new(In {
            volumes: c.volumes.iter().map(volume).collect(),
            seen: self.seen.clone(),
        });
        Ok(Made {
            planner: Arc::new(Sleeper {
                there: there.clone(),
                echo: self.echo.clone(),
                late: c.image.starts_with("late"),
                name: i.name.clone(),
                shares: shares.clone(),
                holds: holds.clone(),
            }),
            container: there,
            data: holds,
        })
    }
}

/// What the daemon of the shared containers under the doze home `home` starts with.
pub(crate) fn host(home: &Path) -> doze_config::Config {
    let env = [("DOZE_HOME".to_owned(), home.to_string_lossy().into_owned())];
    let path = doze_projects::shared::config(home);
    crate::entry::with_options("0.0.0", &doze_config::NoModules, env.into(), |o| {
        doze_config::parse("stack = \"shared\"\n", &path.to_string_lossy(), o, false)
    })
    .unwrap()
}

/// `i` as the containers engine under the doze home `home` has it.
fn in_engine(home: &Path, i: &Instance) -> Arc<ContainerPlanner> {
    let cfg = host(home);
    Arc::new(ContainerPlanner::new(&cfg, i, "doze".into()).unwrap())
}

/// The daemon of the shared containers over a state folder that outlives it.
pub(crate) struct Shared {
    pub d: Daemon,
    pub seen: Arc<Seen>,
    pub dir: PathBuf,
    /// The port that every ask says.
    pub port: u16,
}

/// A port of this test's own, until the process ends. A free one by itself is only free at that moment: other tests, of
/// this run and of the others on the machine, look for theirs too, and two of them were given the same. So it is from a
/// range that `free_port` never looks in, and each has a file that is locked by whoever has the port.
pub(crate) fn own_port() -> u16 {
    static HELD: Mutex<Vec<std::fs::File>> = Mutex::new(Vec::new());
    let locks = std::env::temp_dir().join("doze-test-ports");
    std::fs::create_dir_all(&locks).unwrap();
    for port in 14_000..19_000 {
        let lock = std::fs::File::create(locks.join(port.to_string())).unwrap();
        if lock.try_lock().is_ok() && std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            HELD.lock().unwrap().push(lock);
            return port;
        }
    }
    panic!("no port of its own between 14000 and 19000");
}

/// Closes `stranger`, and waits until its port is nobody's. On Linux a program that another test starts at that moment has
/// a copy of every open socket until it is the new program, so the port stays taken a little longer.
pub(crate) fn let_go(stranger: std::net::TcpListener) {
    let at = stranger.local_addr().unwrap();
    drop(stranger);
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while let Err(e) = std::net::TcpListener::bind(at) {
        assert!(std::time::Instant::now() < end, "{at}: {e}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) async fn daemon(dir: &Path) -> Shared {
    daemon_with(dir, Addressing::Off).await
}

/// [`daemon`] on a machine that gives names so.
pub(crate) async fn daemon_with(dir: &Path, addressing: Addressing) -> Shared {
    let limits = Limits {
        answer: Duration::from_secs(30),
        start: Duration::ZERO,
        again: Duration::from_millis(20),
        ..Limits::default()
    };
    daemon_of(dir, addressing, limits, Arc::default()).await
}

/// [`daemon`] with these limits, over the volumes `seen` has.
pub(crate) async fn daemon_of(
    dir: &Path,
    addressing: Addressing,
    limits: Limits,
    seen: Arc<Seen>,
) -> Shared {
    std::fs::create_dir_all(dir).unwrap();
    let (echo, datagrams) = loop {
        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        // The same port for UDP, which something else may have.
        if let Ok(udp) = UdpSocket::bind(tcp.local_addr().unwrap()).await {
            break (tcp, udp);
        }
    };
    let at = echo.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let mut buf = [0u8; 64];
        while let Ok((n, from)) = datagrams.recv_from(&mut buf).await {
            let _ = datagrams.send_to(&buf[..n], from).await;
        }
    });
    tokio::spawn(async move {
        while let Ok((c, _)) = echo.accept().await {
            tokio::spawn(async move {
                let (mut r, mut w) = tokio::io::split(c);
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    let config = doze_projects::shared::config(&dir.join("home"));
    let of = seen.clone();
    let leads = move || !of.lost.load(Ordering::SeqCst);
    let zone = crate::names::Zone::given_leading(&dir.join("home"), "shared", addressing, leads);
    let e = doze_engine::Engine::builder("shared", dir)
        .home(dir.join("home"))
        .state_file(config.with_file_name(".doze").join("state.json"))
        .build()
        .unwrap();
    let front = Arc::new(crate::front::Front::new(&e, Arc::new(zone)));
    let catalog = Arc::new(crate::entry::catalog(&config).unwrap());
    let live = crate::live::Live::new(catalog, &config, "0.0.0", BTreeMap::new(), front);
    let maker = Fake {
        home: dir.join("home"),
        seen: seen.clone(),
        echo: at,
    };
    let said = dir.join("port");
    let port = std::fs::read_to_string(&said).map_or_else(
        |_| {
            let port = own_port();
            std::fs::write(&said, port.to_string()).unwrap();
            port
        },
        |p| p.parse().unwrap(),
    );
    let shares = Shares::new(doze_fs::fs::RealFs, dir, limits);
    let info = crate::StackInfo::default();
    let d = Daemon::at(e, BTreeMap::new(), info, dir.join("s.sock"))
        .with_live(live)
        .sharing(shares, Box::new(maker));
    bring_all(&d).await;
    Shared {
        d,
        seen,
        dir: dir.to_owned(),
        port,
    }
}

pub(crate) fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dzd-host-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Settings as the wire has them.
pub(crate) fn settings(image: &str, port: u16) -> serde_json::Value {
    serde_json::json!({
        "port": port,
        "container": {
            "image": image,
            "port": port,
            "env": {"PASSWORD": SECRET},
            "volumes": [{"name": "data", "path": "/data", "read_only": false}],
        },
    })
}

/// The value of an `env`, which nothing says.
pub(crate) const SECRET: &str = "pa55word-in-env";

impl Shared {
    pub(crate) fn project(&self, name: &str) -> ShareProject {
        let dir = self.dir.join("code").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("doze.hcl"), "").unwrap();
        ShareProject {
            name: name.into(),
            dir: dir.canonicalize().unwrap().to_string_lossy().into_owned(),
        }
    }

    /// What `project` asks for `name`, an echo.
    pub(crate) fn ask(&self, name: &str, project: &str) -> ShareAsk {
        ShareAsk {
            project: self.project(project),
            name: name.into(),
            settings: settings("echo:1", self.port),
            no_names: true,
            ..ShareAsk::default()
        }
    }

    pub(crate) fn shares(&self) -> &Shares {
        self.d.inner.shares.as_ref().unwrap()
    }

    pub(crate) async fn call(&self, op: Op, ask: ShareAsk) -> Response {
        crate::unary::answer(&self.d, &Request::share(op, ask)).await
    }

    /// Where `project` reaches `name`, ready.
    pub(crate) async fn ready(&self, name: &str, project: &str) -> String {
        self.told(Op::ShareReady, name, project).await.address
    }

    pub(crate) async fn told(&self, op: Op, name: &str, project: &str) -> ShareView {
        let r = self.call(op, self.ask(name, project)).await;
        assert!(r.ok, "{name} for {project}: {}", r.error);
        r.share.unwrap()
    }

    /// `project`'s doze.hcl has `names` alone.
    pub(crate) async fn keeps(&self, project: &str, names: &[&str]) {
        let ask = ShareAsk {
            project: self.project(project),
            names: names.iter().map(|n| (*n).to_owned()).collect(),
            ..ShareAsk::default()
        };
        let r = self.call(Op::ShareKeep, ask).await;
        assert!(r.ok, "{}", r.error);
    }

    pub(crate) async fn quiet(&self, name: &str, project: &str, data: &str) {
        let ask = ShareAsk {
            data: data.into(),
            settings: serde_json::Value::Null,
            ..self.ask(name, project)
        };
        let r = self.call(Op::ShareQuiet, ask).await;
        assert!(r.ok, "{}", r.error);
    }

    pub(crate) fn running(&self, name: &str) -> bool {
        self.d.engine().get(name).unwrap().state.running()
    }

    /// Everybody sees this of `name`.
    pub(crate) async fn view(&self, name: &str) -> InstanceView {
        let r = crate::unary::answer(&self.d, &Request::op(Op::Status)).await;
        r.instances.into_iter().find(|i| i.name == name).unwrap()
    }

    pub(crate) async fn act(&self, op: Op, on: &str) -> Response {
        crate::unary::answer(&self.d, &Request::on(op, on)).await
    }

    pub(crate) fn names(&self) -> Vec<String> {
        let all = self.d.engine().snapshot();
        all.into_iter().map(|i| i.name).collect()
    }

    pub(crate) fn record(&self) -> String {
        std::fs::read_to_string(self.dir.join("shares.json")).unwrap_or_default()
    }

    /// The daemon stopped, and another started from what it left.
    pub(crate) async fn again(self) -> Shared {
        daemon(&self.stopped().await).await
    }

    /// The daemon stopped, with its listeners closed; what it left is in this folder.
    pub(crate) async fn stopped(self) -> PathBuf {
        self.d.engine().shutdown().await;
        // In a process of its own it would do nothing more.
        for name in self.names() {
            self.shares().take(&name);
        }
        let front = self.d.inner.live.as_ref().unwrap().front();
        front.zone().park();
        front.close();
        // Its tasks let the listeners go a moment later.
        tokio::time::sleep(Duration::from_millis(50)).await;
        self.dir.clone()
    }

    pub(crate) async fn end(self) {
        self.d.engine().shutdown().await;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(crate) async fn echoes(at: &str) -> bool {
    let Ok(mut c) = TcpStream::connect(at).await else {
        return false;
    };
    let mut back = [0u8; 2];
    c.write_all(b"hi").await.is_ok() && c.read_exact(&mut back).await.is_ok()
}

/// The same for a datagram, from a new client.
pub(crate) async fn echoes_datagram(at: &str) -> bool {
    let c = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    c.connect(at).await.unwrap();
    c.send(b"hi").await.unwrap();
    let mut buf = [0u8; 2];
    let back = c.recv(&mut buf);
    let back = tokio::time::timeout(Duration::from_millis(500), back).await;
    matches!(back, Ok(Ok(2)))
}

/// Puts a shared container called `name` on the record of the doze home `home`, as if a project had asked for it.
pub(crate) fn record(home: &Path, name: &str) {
    use crate::share::store::{Shared, Store};
    let dir = doze_projects::shared::key(home).dir().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let one = Shared {
        settings: serde_json::from_value(settings("postgres:18", 5432)).unwrap(),
        ..Shared::default()
    };
    let store = Store::open(doze_fs::fs::RealFs, &dir);
    store
        .change(|users| {
            users.insert(name.to_owned(), one);
            Ok(())
        })
        .unwrap();
}
