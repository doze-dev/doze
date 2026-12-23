//! The core's boot sequence, for tests: launch the module, decode the block, check its network, grant listeners, resolve
//! (downloads come from a local build directory), provision, plan, start, and converge when fresh.

use crate::run::{self, Started};
use crate::sandbox::Sandbox;
use doze_module_host::{BoxFuture, Downloads, Running, Services};
use doze_module_proto::msg::error::Error;
use doze_module_proto::msg::hello::caps;
use doze_module_proto::msg::instance::{Address, Instance, Listener, Toolchain};
use doze_module_proto::msg::run::{Ensure, Ensured, Plan, Provisioned, ResolveArgs, WithToolchain};
use doze_module_proto::network;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Engine builds come from one local directory (`DOZE_<ENGINE>_BINDIR` in a module's own tests).
struct LocalBuild {
    bin_dir: PathBuf,
    full: String,
}

impl Downloads for LocalBuild {
    fn resolve_major<'a>(
        &'a self,
        _e: &'a str,
        _m: &'a str,
    ) -> BoxFuture<'a, Result<String, Error>> {
        Box::pin(async move { Ok(self.full.clone()) })
    }
    fn ensure<'a>(&'a self, _r: &'a Ensure) -> BoxFuture<'a, Result<Ensured, Error>> {
        Box::pin(async move {
            Ok(Ensured {
                bin_dir: self.bin_dir.to_string_lossy().into_owned(),
                digest: "sha256:local".into(),
            })
        })
    }
}

/// A module under test.
#[derive(Debug, Clone)]
pub struct Harness {
    /// The module binary.
    pub program: PathBuf,
    pub engine: String,
    /// Where the engine's own binaries are, and the version they are.
    pub bin_dir: PathBuf,
    pub full: String,
}

/// How [`Harness::boot_with`] boots.
#[derive(Debug, Clone, Copy, Default)]
pub struct Boot {
    /// The main listener's backend on loopback TCP, not a socket (Windows, or an engine's TCP path).
    pub tcp: bool,
    /// The data directory cloned from the module's template.
    pub template: bool,
}

/// A booted instance. Stop it with [`Booted::stop`].
#[derive(Debug)]
pub struct Booted {
    pub module: Arc<Running>,
    pub instance: Instance,
    pub toolchain: Toolchain,
    pub fresh: bool,
    /// The plan its processes were started from. A test that wants to see what was planned reads it here: planning
    /// a running instance again is something doze never does, and a module refuses it (the instance's socket
    /// answers).
    pub plan: Plan,
    started: Started,
    _sandbox: Sandbox,
}

/// The target triple of this build, as the host would report it.
pub fn target() -> String {
    let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x86_64"
    };
    let rest = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else if cfg!(windows) {
        "pc-windows-msvc"
    } else {
        "unknown-linux-gnu"
    };
    format!("{arch}-{rest}")
}

fn render(e: &Error) -> String {
    let mut s = e.message.clone();
    for d in &e.diagnostics {
        s.push_str(&format!("\n  at {:?}: {}", d.path, d.message));
        if let Some(h) = &d.hint {
            s.push_str(&format!(" ({h})"));
        }
    }
    s
}

impl Harness {
    /// Starts the module on its own.
    pub async fn module(&self) -> Result<Running, String> {
        self.module_with(None).await
    }

    /// Starts the module with `backends` serving its `wire.accept` hand-offs (a test of a wire filter boots an
    /// instance, then hands this module client connections for it).
    pub async fn module_with(
        &self,
        backends: Option<Arc<dyn doze_module_host::Backends>>,
    ) -> Result<Running, String> {
        let downloads = Arc::new(LocalBuild {
            bin_dir: self.bin_dir.clone(),
            full: self.full.clone(),
        });
        let services = Services {
            downloads,
            backends,
            notices: None,
        };
        doze_module_host::launch(&self.engine, &self.program, services)
            .await
            .map_err(|e| render(&e))
    }

    /// Boots the module's own published example: the example must work, or the registry would publish a lie.
    pub async fn boot_example(&self) -> Result<Booted, String> {
        let example = self.module().await?.manifest.example;
        self.boot(&example).await
    }

    /// Boots one block of literal HCL in a fresh sandbox.
    pub async fn boot(&self, hcl: &str) -> Result<Booted, String> {
        self.boot_with(hcl, Boot::default()).await
    }

    /// The module, the sandbox and the decoded instance, its listeners granted (main on loopback TCP if `tcp`).
    async fn prepare(
        &self,
        hcl: &str,
        tcp: bool,
    ) -> Result<(Arc<Running>, Sandbox, Instance), String> {
        let sandbox = Sandbox::new().map_err(|e| e.to_string())?;
        let module = Arc::new(self.module().await?);
        let parsed =
            crate::hcl::parse_block(hcl, &module.manifest.schema).map_err(|e| e.to_string())?;
        if parsed.engine != self.engine {
            return Err(format!(
                "the block is `{}`, the module is `{}`",
                parsed.engine, self.engine
            ));
        }
        let mut instance = new_instance(parsed, &sandbox)?;
        module.decode(&instance).await.map_err(|e| render(&e))?;
        let listeners = checked_network(&module, &instance).await?;
        let socket = module
            .manifest
            .backend_socket
            .as_ref()
            .map(|s| s.replace("{port}", &module.manifest.default_port.to_string()));
        instance.listeners = crate::grant::grant(&listeners, &sandbox, &instance, socket)?;
        if tcp && let Some(main) = instance.listeners.get_mut(network::MAIN) {
            let port = crate::sandbox::free_port().map_err(|e| e.to_string())?;
            main.backend = Address::Tcp(format!("127.0.0.1:{port}"));
        }
        Ok((module, sandbox, instance))
    }

    /// Boots one block as `how` says: with a TCP backend, or from the module's shared template (made, then cloned
    /// into the data directory before provision, as the core does for a first boot); converge runs on a fresh or a
    /// cloned data directory.
    pub async fn boot_with(&self, hcl: &str, how: Boot) -> Result<Booted, String> {
        self.boot_inner(hcl, how, None, None).await
    }

    /// [`Harness::boot_with`], with `meanwhile` run once, on the first try, between granting the instance its ports
    /// and starting it: what another program could do in that gap. The harness's own test takes a granted port there.
    #[doc(hidden)]
    pub async fn boot_meanwhile(
        &self,
        hcl: &str,
        how: Boot,
        meanwhile: impl FnOnce(&Instance) + Send + 'static,
    ) -> Result<Booted, String> {
        self.boot_inner(hcl, how, None, Some(Box::new(meanwhile)))
            .await
    }

    /// Boots one block on a data directory that already holds `seed`'s files (copied in before provision), as an
    /// instance whose folder another build left: provision finds it there, so converge does not run.
    pub async fn boot_seeded(
        &self,
        hcl: &str,
        how: Boot,
        seed: &std::path::Path,
    ) -> Result<Booted, String> {
        self.boot_inner(hcl, how, Some(seed), None).await
    }

    /// Boots in a fresh sandbox on freshly granted ports, again when a try lost one of its ports to another program
    /// between the grant and the engine's bind (`crate::lost`), up to [`crate::lost::TRIES`] times.
    async fn boot_inner(
        &self,
        hcl: &str,
        how: Boot,
        seed: Option<&std::path::Path>,
        mut meanwhile: Option<Meanwhile>,
    ) -> Result<Booted, String> {
        let mut tries = 0;
        loop {
            tries += 1;
            let (module, sandbox, instance) = self.prepare(hcl, how.tcp).await?;
            let ports = crate::lost::granted_ports(&instance.listeners);
            if let Some(m) = meanwhile.take() {
                m(&instance);
            }
            match self
                .boot_prepared(module, sandbox, instance, how, seed)
                .await
            {
                Err(e) if tries < crate::lost::TRIES && crate::lost::lost(&e, &ports) => {
                    eprintln!(
                        "doze-module-test: a port of {ports:?} was taken before the engine could bind it; \
                         booting again on fresh ports ({e})"
                    );
                }
                done => return done,
            }
        }
    }

    /// One boot of a prepared instance: seed, resolve, template, provision, plan, start, and converge when fresh.
    async fn boot_prepared(
        &self,
        module: Arc<Running>,
        sandbox: Sandbox,
        mut instance: Instance,
        how: Boot,
        seed: Option<&std::path::Path>,
    ) -> Result<Booted, String> {
        if let Some(seed) = seed {
            copy_tree(seed, std::path::Path::new(&instance.data_dir)).map_err(|e| e.to_string())?;
        }
        let args = ResolveArgs {
            instance: instance.clone(),
            target: target(),
            pins: vec![],
        };
        let toolchain = module
            .resolve(&args)
            .await
            .map_err(|e| render(&e))?
            .toolchain;
        instance.toolchain = Some(toolchain.clone());
        if how.template {
            let tmpl = sandbox
                .root()
                .join("template")
                .to_string_lossy()
                .into_owned();
            module
                .template_ensure(&toolchain, &tmpl)
                .await
                .map_err(|e| render(&e))?;
            module
                .template_clone(&tmpl, &instance.data_dir)
                .await
                .map_err(|e| render(&e))?;
        }
        let with = WithToolchain {
            instance: instance.clone(),
            toolchain: toolchain.clone(),
        };
        let fresh = module.provision(&with).await.map_err(|e| render(&e))? == Provisioned::Fresh;
        let plan = module.plan(&with).await.map_err(|e| render(&e))?;
        let started = run::start(
            &plan,
            &sandbox.logs().map_err(|e| e.to_string())?,
            Duration::from_secs(90),
        )
        .await?;
        if (fresh || how.template)
            && module.manifest.caps & caps::CONVERGE != 0
            && let Err(e) = module.converge(&with).await
        {
            // Stopped as declared, not killed on drop (a killed PostgreSQL leaves its shared memory: run::start).
            started.stop(run::FAILED_BOOT_GRACE).await;
            return Err(render(&e));
        }
        Ok(Booted {
            module,
            instance,
            toolchain,
            fresh,
            plan,
            started,
            _sandbox: sandbox,
        })
    }
}

impl Booted {
    /// Where the instance's main backend listens.
    pub fn backend(&self) -> Option<Address> {
        self.instance
            .listeners
            .get(network::MAIN)
            .map(|g| g.backend.clone())
    }

    /// What its processes with `notify` say is wrong (the module's health report, read as the core reads it).
    pub fn health(&self) -> &crate::health::Health {
        self.started.health()
    }

    /// A process's output so far.
    pub fn log(&self, process: &str) -> String {
        self.started.log(process)
    }

    /// Stops the instance; how each process ended.
    pub async fn stop(
        self,
        grace: Duration,
    ) -> Vec<(String, std::io::Result<doze_os::tree::Stopped>)> {
        self.started.stop(grace).await
    }

    /// Stops the instance; how each process ended, and what it printed (its last words on the way out included).
    pub async fn stop_logged(self, grace: Duration) -> (Stops, String) {
        self.started.stop_logged(grace).await
    }

    /// What doze does to an idle instance and then to its next client: stop it gracefully, then provision (it is
    /// already there), plan and start it again in the same sandbox. How each process ended, and the instance awake.
    pub async fn sleep_and_wake(self, grace: Duration) -> Result<(Stops, Booted), String> {
        let Booted {
            module,
            instance,
            toolchain,
            started,
            _sandbox: sandbox,
            ..
        } = self;
        let stops = started.stop(grace).await;
        let with = WithToolchain {
            instance: instance.clone(),
            toolchain: toolchain.clone(),
        };
        let fresh = module.provision(&with).await.map_err(|e| render(&e))? == Provisioned::Fresh;
        let plan = module.plan(&with).await.map_err(|e| render(&e))?;
        let logs = sandbox.logs().map_err(|e| e.to_string())?;
        let started = wake(&plan, &logs, &instance).await?;
        let awake = Booted {
            module,
            instance,
            toolchain,
            fresh,
            plan,
            started,
            _sandbox: sandbox,
        };
        Ok((stops, awake))
    }
}

/// Starts a slept instance's plan again on the ports it already has (the core keeps them across a sleep). Asleep,
/// they are free for another program's probe to hold for a moment, so a start that lost one is made again a little
/// later, up to [`crate::lost::TRIES`] times.
async fn wake(plan: &Plan, logs: &std::path::Path, instance: &Instance) -> Result<Started, String> {
    let ports = crate::lost::granted_ports(&instance.listeners);
    let mut tries = 0;
    loop {
        tries += 1;
        match run::start(plan, logs, Duration::from_secs(90)).await {
            Err(e) if tries < crate::lost::TRIES && crate::lost::lost(&e, &ports) => {
                eprintln!(
                    "doze-module-test: a port of {ports:?} was held at wake; starting again ({e})"
                );
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            done => return done,
        }
    }
}

/// What [`Harness::boot_meanwhile`] runs between the grant and the start.
type Meanwhile = Box<dyn FnOnce(&Instance) + Send>;

/// How each process of an instance ended.
pub type Stops = Vec<(String, std::io::Result<doze_os::tree::Stopped>)>;

fn new_instance(parsed: crate::hcl::Parsed, sandbox: &Sandbox) -> Result<Instance, String> {
    Ok(Instance {
        data_dir: sandbox
            .data_dir(&parsed.name)
            .to_string_lossy()
            .into_owned(),
        socket_dir: sandbox
            .socket_dir(&parsed.name)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into_owned(),
        host: format!("{}.test.doze", parsed.name),
        // A test's relative paths (a seed file) are relative to the crate under test, where cargo runs it.
        dir: std::env::current_dir()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default(),
        name: parsed.name,
        engine: parsed.engine,
        version: parsed.version,
        spec: parsed.spec,
        containers: None,
        listeners: BTreeMap::new(),
        deps: vec![],
        toolchain: None,
    })
}

/// The module's listeners, which must be valid and the same every time for the same instance (the core caches them).
async fn checked_network(module: &Running, instance: &Instance) -> Result<Vec<Listener>, String> {
    let listeners = module.network(instance).await.map_err(|e| render(&e))?;
    if module.network(instance).await.map_err(|e| render(&e))? != listeners {
        return Err(
            "network answered differently for the same instance: it must be a pure function".into(),
        );
    }
    let errs = network::validate(&listeners);
    if !errs.is_empty() {
        return Err(format!("invalid listeners: {}", errs.join("; ")));
    }
    Ok(listeners)
}

/// Copies the files and folders under `from` into `to` (made if missing).
fn copy_tree(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let dest = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_tree(&e.path(), &dest)?;
        } else {
            std::fs::copy(e.path(), dest)?;
        }
    }
    Ok(())
}
