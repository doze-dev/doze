//! One running module process: launched through doze-os, introduced by its hello, called through typed methods.

use crate::hands::{Closing, Hands};
use crate::services::{self, Services};
use doze_module_proto::method::Method;
use doze_module_proto::msg::blocks::{Children, ChildrenArgs, ValueAnswer, ValueArgs};
use doze_module_proto::msg::calls::{
    PruneArgs, RunAction, Shutdown, TemplateClone, TemplateEnsure, Unit,
};
use doze_module_proto::msg::console::{Resource, TailArgs, WireAccept};
use doze_module_proto::msg::error::{Error, ErrorKind};
use doze_module_proto::msg::hello::{Hello, Manifest};
use doze_module_proto::msg::instance::{Connection, Instance, Listener, Object, Toolchain};
use doze_module_proto::msg::run::{
    Plan, Provisioned, ResolveArgs, Resolved, Restart, WithToolchain,
};
use doze_module_proto::msg::value::Value;
use doze_module_proto::peer::{self, CallOpts, Peer, Stream};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Deadlines the host gives each kind of call.
const QUICK: Duration = Duration::from_secs(10);
const SLOW: Duration = Duration::from_secs(30 * 60);

/// A module process the host talks to.
#[derive(Debug)]
pub struct Running {
    pub engine: String,
    pub release: String,
    pub manifest: Manifest,
    peer: Peer,
    child: Mutex<Option<tokio::process::Child>>,
    last_used: Mutex<Instant>,
    /// Calls in flight (a download in `resolve` may take minutes, a hand-off lasts as long as its client): the module is
    /// not idle while any is.
    in_flight: AtomicUsize,
    /// The connections each hand-off in flight has counted.
    hands: Arc<Hands>,
}

/// Starts `program` as the module for `engine` and waits for its hello.
pub async fn launch(engine: &str, program: &Path, services: Services) -> Result<Running, Error> {
    let mut cmd = doze_os::start::async_program(program);
    cmd.kill_on_drop(true);
    let (child, ch) = doze_os::channel::spawn_module(cmd).await.map_err(|e| {
        Error::new(
            ErrorKind::Unavailable,
            format!("starting the {engine} module ({}): {e}", program.display()),
        )
    })?;
    let notices = services::notices(engine.to_string(), services.notices.clone());
    let hands = Arc::new(Hands::default());
    let (peer, hello): (Peer, Hello) =
        peer::accept_module(ch, services::handler(services, hands.clone()), notices).await?;
    if hello.manifest.engine != engine {
        return Err(Error::new(
            ErrorKind::Invalid,
            format!(
                "{} is the {} module, not {engine}",
                program.display(),
                hello.manifest.engine
            ),
        ));
    }
    Ok(Running {
        engine: engine.to_string(),
        release: hello.release,
        manifest: hello.manifest,
        peer,
        child: Mutex::new(Some(child)),
        last_used: Mutex::new(Instant::now()),
        in_flight: AtomicUsize::new(0),
        hands,
    })
}

impl Running {
    async fn call<A, R>(&self, m: Method, args: &A, deadline: Duration) -> Result<R, Error>
    where
        A: minicbor::Encode<()>,
        R: for<'b> minicbor::Decode<'b, ()>,
    {
        // Counted while in flight, and uncounted even when the caller drops the call (a cancelled start).
        let _busy = Busy::enter(self);
        self.peer
            .call(
                m,
                args,
                CallOpts {
                    deadline: Some(deadline),
                    ..CallOpts::default()
                },
            )
            .await
    }

    /// Whether the module's channel is still open.
    pub fn is_alive(&self) -> bool {
        !self.peer.is_closed()
    }

    /// How long since the host's last call to it ended; zero while a call is in flight.
    pub fn idle_for(&self) -> Duration {
        if self.in_flight.load(Ordering::SeqCst) > 0 {
            return Duration::ZERO;
        }
        self.last_used
            .lock()
            .map(|t| t.elapsed())
            .unwrap_or_default()
    }

    pub async fn decode(&self, i: &Instance) -> Result<(), Error> {
        self.call::<_, Unit>(Method::Decode, i, QUICK)
            .await
            .map(drop)
    }
    pub async fn network(&self, i: &Instance) -> Result<Vec<Listener>, Error> {
        self.call(Method::Network, i, QUICK).await
    }
    pub async fn connection(&self, i: &Instance) -> Result<Connection, Error> {
        self.call(Method::Connection, i, QUICK).await
    }
    pub async fn attributes(&self, i: &Instance) -> Result<BTreeMap<String, Value>, Error> {
        self.call(Method::Attributes, i, QUICK).await
    }
    pub async fn backend_url(&self, i: &Instance) -> Result<String, Error> {
        self.call(Method::BackendUrl, i, QUICK).await
    }
    pub async fn resolve(&self, a: &ResolveArgs) -> Result<Resolved, Error> {
        self.call(Method::Resolve, a, SLOW).await
    }
    pub async fn provision(&self, a: &WithToolchain) -> Result<Provisioned, Error> {
        self.call(Method::Provision, a, SLOW).await
    }
    pub async fn plan(&self, a: &WithToolchain) -> Result<Plan, Error> {
        self.call(Method::Plan, a, QUICK).await
    }
    pub async fn converge(&self, a: &WithToolchain) -> Result<(), Error> {
        self.call::<_, Unit>(Method::Converge, a, SLOW)
            .await
            .map(drop)
    }
    pub async fn objects(&self, i: &Instance) -> Result<Vec<Object>, Error> {
        self.call(Method::Objects, i, QUICK).await
    }
    pub async fn prune(&self, a: &PruneArgs) -> Result<(), Error> {
        self.call::<_, Unit>(Method::Prune, a, SLOW).await.map(drop)
    }
    pub async fn template_ensure(&self, tc: &Toolchain, dir: &str) -> Result<(), Error> {
        let a = TemplateEnsure {
            toolchain: tc.clone(),
            template_dir: dir.to_string(),
        };
        self.call::<_, Unit>(Method::TemplateEnsure, &a, SLOW)
            .await
            .map(drop)
    }
    pub async fn template_clone(&self, from: &str, to: &str) -> Result<(), Error> {
        let a = TemplateClone {
            template_dir: from.to_string(),
            dest_dir: to.to_string(),
        };
        self.call::<_, Unit>(Method::TemplateClone, &a, SLOW)
            .await
            .map(drop)
    }
    pub async fn health(&self, i: &Instance) -> Result<(), Error> {
        self.call::<_, Unit>(Method::Health, i, QUICK)
            .await
            .map(drop)
    }
    pub async fn restart_policy(&self, i: &Instance) -> Result<Restart, Error> {
        self.call(Method::Restart, i, QUICK).await
    }
    pub async fn resources(&self, i: &Instance) -> Result<Vec<Resource>, Error> {
        self.call(Method::Resources, i, QUICK).await
    }
    pub async fn run_action(&self, a: &RunAction) -> Result<String, Error> {
        self.call(Method::RunAction, a, SLOW).await
    }
    /// Whether the module may be asked `method`: it declared the capability, and the agreed protocol minor has it.
    pub fn offers(&self, method: Method) -> bool {
        self.peer.can_call(method)
    }
    /// Part of one value in full.
    pub async fn value(&self, a: &ValueArgs) -> Result<ValueAnswer, Error> {
        self.call(Method::Value, a, QUICK).await
    }
    /// One page of a tree folder's children.
    pub async fn children(&self, a: &ChildrenArgs) -> Result<Children, Error> {
        self.call(Method::Children, a, QUICK).await
    }
    /// Moves an instance's data to the version its block declares (it may fetch the builds it needs); what it did.
    pub async fn migrate(&self, a: &ResolveArgs) -> Result<String, Error> {
        self.call(Method::Migrate, a, SLOW).await
    }

    /// A console stream; drop it to stop.
    pub fn tail(&self, a: &TailArgs) -> Result<Stream, Error> {
        self.peer.stream(Method::Tail, a, CallOpts::default())
    }

    /// Hands a client connection to the module for its whole life; returns when the module is done with it. The
    /// module is busy (not stopped as idle) while it has the connection, and the connections it counted for it are
    /// given back when the call ends, however it ends: a module gone mid-splice leaves nothing counted.
    pub async fn wire_accept(
        &self,
        conn: std::net::TcpStream,
        a: &WireAccept,
    ) -> Result<(), Error> {
        let _busy = Busy::enter(self);
        // The holds the module counted are given back when this future ends. Never end it before the call does (no
        // `select!` or abort around it): the module would still be splicing, uncounted, and the instance could sleep
        // under its clients.
        let closing = Closing {
            hands: &self.hands,
            id: OnceLock::new(),
        };
        let opts = CallOpts {
            handle: Some(doze_os::channel::Passable::from(conn)),
            ..CallOpts::default()
        };
        let noted = |id| {
            self.hands.open(id, &a.instance);
            let _ = closing.id.set(id);
        };
        let r = self
            .peer
            .call_noted::<_, Unit>(Method::WireAccept, a, opts, noted)
            .await
            .map(drop);
        drop(closing);
        r
    }

    /// Asks the module to exit within `grace`, then makes sure it has.
    pub async fn shutdown(&self, grace: Duration) {
        let ms = u32::try_from(grace.as_millis()).unwrap_or(u32::MAX);
        let _ = self
            .call::<_, Unit>(Method::Shutdown, &Shutdown { grace_ms: ms }, grace)
            .await;
        let child = self.child.lock().ok().and_then(|mut c| c.take());
        if let Some(mut c) = child
            && tokio::time::timeout(grace, c.wait()).await.is_err()
        {
            let _ = c.start_kill();
        }
    }
}

/// One call in flight: idle counts from when the last one ended, whether it finished or was dropped.
struct Busy<'a>(&'a Running);

impl<'a> Busy<'a> {
    fn enter(r: &'a Running) -> Busy<'a> {
        r.in_flight.fetch_add(1, Ordering::SeqCst);
        Busy(r)
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        if let Ok(mut t) = self.0.last_used.lock() {
            *t = Instant::now();
        }
        self.0.in_flight.fetch_sub(1, Ordering::SeqCst);
    }
}
