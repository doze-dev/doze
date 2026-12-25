//! The engine as the commands reach it: where its directories are, and one connection over its control protocol
//! through the light client (`doze-containers-client`), never the engine itself.
//!
//! Where, as the engine computes it (`doze_containers_client::dirs`): on macOS under Doze's home
//! (`<home>/containers/{run,data,logs/engine.log}`, the run directory under `$TMPDIR` when its socket path would be
//! too long); on Linux the root service's `/run/doze-containers`. `DOZE_CONTAINERS_RUN` and `DOZE_CONTAINERS_DATA`
//! override them, as they do for the daemon, so one variable points both at a test engine.

use crate::Io;
use crate::cmd::Run;
use doze_containers_client::control::{Answer, DiskView, EngineView, Event, Op};
use doze_containers_client::dirs::{self, Dirs};
use doze_containers_client::{Client, ConnectError, Fault};
use doze_containers_view::Container;
use doze_containers_view::problem::{self, Down};
use doze_containers_view::{Os, Problem};
use std::path::PathBuf;

/// The engine's directories on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub run: PathBuf,
    pub data: PathBuf,
    /// The daemon's own log. A Linux root service logs to journald instead.
    pub log: PathBuf,
    /// The run directory is the system's (a Linux root service).
    pub system: bool,
}

impl Place {
    pub(crate) fn of(io: &Io<'_>) -> Place {
        let tmp = io
            .var("TMPDIR")
            .map_or_else(std::env::temp_dir, PathBuf::from);
        let home = Dirs::under(&io.home, &tmp);
        let system = cfg!(target_os = "linux");
        let (run, data) = if system {
            (
                PathBuf::from(dirs::SYSTEM_RUN),
                PathBuf::from(dirs::SYSTEM_DATA),
            )
        } else {
            (home.run, home.data)
        };
        let run_var = io.var("DOZE_CONTAINERS_RUN").map(PathBuf::from);
        Place {
            system: system && run_var.is_none(),
            run: run_var.unwrap_or(run),
            data: io.var("DOZE_CONTAINERS_DATA").map_or(data, PathBuf::from),
            log: home.log,
        }
    }

    /// The socket the commands speak the control protocol on. Every socket the daemon listens on speaks both
    /// protocols; a Linux root service has one, the Docker socket (systemd holds only that one, 0660 for the
    /// group), so it is used there. Elsewhere the daemon's own control socket.
    pub(crate) fn socket(&self) -> PathBuf {
        if self.system {
            self.docker_socket()
        } else {
            self.run.join(dirs::CONTROL_SOCKET)
        }
    }

    /// The Docker Engine API's socket.
    pub(crate) fn docker_socket(&self) -> PathBuf {
        self.run.join(dirs::DOCKER_SOCKET)
    }

    /// `unix:///…/docker.sock`: what DOCKER_HOST is set to.
    pub(crate) fn docker_host(&self) -> String {
        format!("unix://{}", self.docker_socket().display())
    }
}

/// Nothing answers at `socket`: said with what was found there and the one fix.
/// An engine uninstalled on purpose (its note in the install record) is said as that, with `install` as the fix,
/// unless the engine was named elsewhere (`DOZE_CONTAINERS_RUN`).
pub(crate) fn down(x: &Run<'_, '_>, socket: &std::path::Path, why: &std::io::Error) -> Problem {
    if x.io.var("DOZE_CONTAINERS_RUN").is_none()
        && let Some(gone) = doze_containers_client::uninstalled::read(&x.io.home)
    {
        return doze_containers_view::activation::uninstalled(&gone.day(), x.inv);
    }
    let found = if why.kind() == std::io::ErrorKind::PermissionDenied {
        Down::Denied
    } else if socket.exists() {
        Down::Dead(why.to_string())
    } else {
        Down::Missing
    };
    let (start, found_daemon) = start(x);
    problem::engine_down(
        &socket.display().to_string(),
        &found,
        Os::here(),
        &start,
        found_daemon,
    )
}

/// How the engine is started on this system (`problem::start_engine`), and whether its program was found.
pub(crate) fn start(x: &Run<'_, '_>) -> (String, bool) {
    let daemon = crate::cmd::engine_program(x).map(|p| p.display().to_string());
    let start = problem::start_engine(
        Os::here(),
        daemon.as_deref(),
        &x.io.home.display().to_string(),
        x.inv,
    );
    (start, daemon.is_some())
}

/// One connection to the engine.
#[derive(Debug)]
pub(crate) struct Conn(pub(crate) Client);

impl Conn {
    /// Connects and exchanges hellos (naming itself `cli`). Connecting starts a socket-activated daemon, never the
    /// VM.
    pub(crate) fn open(x: &Run<'_, '_>, place: &Place) -> Result<Conn, Problem> {
        Self::open_as(x, place, "cli")
    }

    /// Connects naming itself `who` in its hello: what the engine then says asked (a wake, a stop). The doctor's
    /// real tests are `doctor`, so their wake is not said as a `dzc wake` nobody typed.
    pub(crate) fn open_as(x: &Run<'_, '_>, place: &Place, who: &str) -> Result<Conn, Problem> {
        let socket = place.socket();
        Client::connect_as(&socket, who, x.io.version)
            .map(Conn)
            .map_err(|e| match e {
                ConnectError::NoEngine { socket, why } => down(x, &socket, &why),
                ConnectError::Protocol { message, .. } => {
                    problem::other_protocol(message, Os::here(), x.inv)
                }
                e @ ConnectError::Broken(_) => {
                    problem::other_protocol(e.to_string(), Os::here(), x.inv)
                }
            })
    }

    /// A unary request; the engine's refusal as a problem.
    pub(crate) fn call(&mut self, op: Op) -> Result<Answer, Problem> {
        self.0.call(op).map_err(|f| problem::fault(&f))
    }

    /// A unary request, its fault as it came (the caller branches on its code).
    pub(crate) fn try_call(&mut self, op: Op) -> Result<Answer, Fault> {
        self.0.call(op)
    }

    /// `engine.status`: never wakes anything.
    pub(crate) fn status(&mut self) -> Result<EngineView, Problem> {
        match self.call(Op::EngineStatus)? {
            Answer::Engine(e) => Ok(e),
            _ => Err(problem::unexpected("engine.status")),
        }
    }

    /// `container.list`: from stored state, never wakes anything.
    pub(crate) fn containers(&mut self) -> Result<Vec<Container>, Problem> {
        match self.call(Op::ContainerList)? {
            Answer::Containers(c) => Ok(Container::all(c)),
            _ => Err(problem::unexpected("container.list")),
        }
    }

    /// `disk.usage`: from kept totals, never wakes anything.
    pub(crate) fn disk(&mut self) -> Result<DiskView, Problem> {
        match self.call(Op::DiskUsage)? {
            Answer::Disk(d) => Ok(d),
            _ => Err(problem::unexpected("disk.usage")),
        }
    }

    /// `events {since}`, each event to `each` until it says stop or the stream ends.
    pub(crate) fn events(
        &mut self,
        since: Option<u64>,
        each: impl FnMut(Event) -> bool,
    ) -> Result<(), Problem> {
        self.0.events(since, each).map_err(|f| problem::fault(&f))
    }
}
