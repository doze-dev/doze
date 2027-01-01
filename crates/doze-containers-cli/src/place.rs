//! The engine as the commands reach it: where its directories are, and one connection over its control protocol
//! through the light client (`doze-containers-client`), never the engine itself.
//!
//! Where is `doze_containers_client::place`'s to say, for these as for a stack's daemon and the app.

use crate::Io;
use crate::cmd::Run;
use crate::cmd::wait::{self, Wait};
use doze_containers_client::control::{Answer, DiskView, EngineView, Event, Op};
use doze_containers_client::place::{Asked, RUN_VAR};
use doze_containers_client::{Client, ConnectError, Fault};
use doze_containers_view::Container;
use doze_containers_view::problem::{self, Down};
use doze_containers_view::{Os, Problem};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub(crate) use doze_containers_client::place::Place;

/// The engine these commands talk to.
pub(crate) fn of(io: &Io<'_>) -> Place {
    let tmp = io
        .var("TMPDIR")
        .map_or_else(std::env::temp_dir, PathBuf::from);
    let asked = Asked {
        home: &io.home,
        tmp: &tmp,
        test: doze_os::guard::kept_from_the_machine(),
    };
    Place::of(&asked, |name| io.var(name))
}

/// Nothing answers at `socket`: said with what was found there and the one fix.
/// An engine uninstalled on purpose (its note in the install record) is said as that, with `install` as the fix,
/// unless the engine was named elsewhere (`DOZE_CONTAINERS_RUN`).
pub(crate) fn down(x: &Run<'_, '_>, socket: &std::path::Path, why: &std::io::Error) -> Problem {
    if x.io.var(RUN_VAR).is_none()
        && let Some(gone) = doze_containers_client::uninstalled::read(&x.io.home)
    {
        return doze_containers_view::activation::uninstalled(&gone.day(), x.inv);
    }
    let found = Down::found(socket, why, doze_os::privilege::joined_since);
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

/// The connection that did not begin.
fn refused(x: &Run<'_, '_>, e: ConnectError) -> Problem {
    match e {
        ConnectError::Silent(silent) => problem::engine_silent(silent.to_string(), silent.fix()),
        ConnectError::NoEngine { socket, why } => down(x, &socket, &why),
        ConnectError::Protocol { message, .. } => problem::other_protocol(message, x.inv),
        e @ ConnectError::Broken(_) => problem::other_protocol(e.to_string(), x.inv),
    }
}

/// How long an engine has for a small question.
const SOON: Duration = Duration::from_secs(2);

/// One connection to the engine.
#[derive(Debug)]
pub(crate) struct Conn(pub(crate) Client);

impl Conn {
    /// Connects and exchanges hellos (naming itself `cli`), saying so when that takes long. Connecting starts a
    /// socket-activated daemon, never the VM.
    pub(crate) fn open(x: &mut Run<'_, '_>, place: &Place) -> Result<Conn, Problem> {
        let greets = Self::greets(x, place, "cli");
        let quick = Wait {
            to: "to answer",
            wakes: false,
            usually: None,
        };
        let greeted = wait::said(x, quick, greets)?.0;
        greeted.map_err(|e| refused(x, e))
    }

    /// Connects naming itself `who` in its hello: what the engine then says asked (a wake, a stop). The doctor's
    /// real tests are `doctor`, so their wake is not said as a `dzc wake` nobody typed.
    pub(crate) fn open_as(x: &Run<'_, '_>, place: &Place, who: &str) -> Result<Conn, Problem> {
        Self::greets(x, place, who)().map_err(|e| refused(x, e))
    }

    /// The hello, waited for as `doze_containers_client::patience` says.
    fn greets(
        x: &Run<'_, '_>,
        place: &Place,
        who: &str,
    ) -> impl FnOnce() -> Result<Conn, ConnectError> + Send + use<> {
        let (socket, who, version) = (place.socket(), who.to_owned(), x.io.version.to_owned());
        move || Client::connect_as(&socket, &who, &version).map(Conn)
    }

    /// A unary request; the engine's refusal as a problem.
    pub(crate) fn call(&mut self, op: Op) -> Result<Answer, Problem> {
        self.0.call(op).map_err(|f| problem::fault(&f))
    }

    /// A connection for a small question on the way out: two seconds for the hello, and for each answer. `None`: the
    /// engine says nothing, or is not there.
    pub(crate) fn quick(x: &Run<'_, '_>, place: &Place) -> Option<Conn> {
        let client = Client::connect_within(&place.socket(), "cli", x.io.version, SOON);
        client.ok().map(Conn)
    }

    /// Tells the engine of a small thing (a terminal's new size, Ctrl-C), and waits two seconds for its answer at most:
    /// whether one came. An engine that gave none is told no more on this connection. Only for a connection that is used
    /// for nothing else: a later call would find its time over.
    pub(crate) fn tell(&mut self, op: Op) -> bool {
        if !self.0.is_lost() {
            self.0.give_up_at(Instant::now() + SOON);
            let _ = self.0.call(op);
        }
        !self.0.is_lost()
    }

    /// A unary request that has `limit` for its answer: an engine whose machine hangs takes it and says nothing. `None`:
    /// nothing was said, and the connection is of no more use.
    pub(crate) fn call_within(&mut self, op: Op, limit: Duration) -> Option<Result<Answer, Fault>> {
        self.0.give_up_at(Instant::now() + limit);
        let said = self.0.call(op);
        (!self.0.is_lost()).then_some(said)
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
