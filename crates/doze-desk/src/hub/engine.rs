//! The engine hub: the app's one view of the containers engine. A thread follows the engine's `events` and
//! folds them into an [`EngineState`]; a second samples `stats` while a window shows; a person's asks go on a
//! short-lived connection of their own.
//!
//! The app never wakes the engine by looking. Everything read here is from what the engine keeps
//! (`engine.status`, `container.list`, `image.list`, `volume.list`, `disk.usage`, a dry `disk.reclaim`, `events`,
//! `stats`), none of which wakes the VM. Only [`Hub::engine_ask`] (a person asked)
//! sends anything that does.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use doze_containers_client::control::Op;
use doze_containers_view::Container;

use super::{Hub, Shared};
use crate::act::first_start;
use crate::containers::logs::LogRead;
use crate::containers::{Ask, EngineState};
use crate::stack::lock;
use doze_projects::StackKey;

mod browse;
#[cfg(unix)]
mod dial;
#[cfg(unix)]
pub(super) use socket::{answers, tell};
mod power_off;
mod settings;
mod shell;
#[cfg(unix)]
mod socket;

/// Where the hub hears the engine from.
#[derive(Debug, Clone, Default)]
pub enum EngineSource {
    /// Nowhere: the app shows no engine.
    #[default]
    Off,
    /// A state given whole (a shot's fixture, a test).
    Fixed(Box<EngineState>),
    /// The engine's control socket.
    Socket(PathBuf),
}

impl EngineSource {
    /// The engine of the doze home `home`, where every program of doze's looks for it.
    #[must_use]
    pub fn under(home: &Path) -> EngineSource {
        let test = doze_os::guard::kept_from_the_machine();
        EngineSource::Socket(doze_containers_client::place::Place::here(home, test).socket())
    }
}

/// Why the stack's `verb` of its block (`stack`, `block`) is not done, by the container among `known` and as
/// `read` has it afresh; `None` when it is, or when there is no such container or nothing to read. `older`: the
/// stack's daemon does not follow the engine (`Routed::not_done`).
fn not_followed(
    known: &[Container],
    (stack, block, older): (&str, &str, bool),
    verb: doze_containers_view::stack::StackVerb,
    read: impl FnOnce(&str) -> Option<Container>,
) -> Option<String> {
    let c = known.iter().find(|c| {
        doze_containers_view::verbs::stack_of(c).is_some_and(|(s, b)| s == stack && b == block)
    })?;
    let r = doze_containers_view::stack::route(c, verb)?;
    r.not_done_said(&read(&c.name)?, older)
}

pub(super) fn now_ms(shared: &Shared) -> u64 {
    shared
        .o
        .clock
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

pub(super) fn start(shared: &Arc<Shared>) {
    match &shared.o.engine {
        EngineSource::Off => {}
        EngineSource::Fixed(state) => *lock(&shared.engine) = state.as_ref().clone(),
        #[cfg(unix)]
        EngineSource::Socket(socket) => socket::start(shared, socket),
        // The engine's control socket is a Unix socket: elsewhere there is no engine to hear.
        #[cfg(not(unix))]
        EngineSource::Socket(_) => lock(&shared.engine).reach = crate::containers::Reach::NoEngine,
    }
}

fn op(ask: Ask, target: &str, force: bool) -> Op {
    let container = target.to_owned();
    match ask {
        Ask::Start => Op::ContainerStart { container },
        Ask::Sleep => Op::ContainerSleep {
            container,
            if_unused: false,
        },
        Ask::Stop => Op::ContainerStop {
            container,
            grace_secs: None,
        },
        Ask::Remove => Op::ContainerRemove {
            container,
            force,
            volumes: false,
        },
        Ask::WakeEngine => Op::EngineWake,
        Ask::SleepEngine => Op::EngineStop { force, exit: false },
        Ask::Clean => Op::DiskReclaim {
            dry_run: false,
            volumes: false,
        },
        Ask::RemoveVolume => Op::VolumeRemove { name: container },
    }
}

impl Hub {
    /// Now, in milliseconds since the epoch: the clock the engine's times are read against.
    #[must_use]
    pub fn now_ms(&self) -> u64 {
        now_ms(&self.shared)
    }

    /// The engine as last heard.
    #[must_use]
    pub fn engine(&self) -> EngineState {
        let mut e = lock(&self.shared.engine).clone();
        let off: Vec<String> = e
            .containers
            .iter()
            .filter(|c| self.stack_off(c))
            .map(|c| c.name.clone())
            .collect();
        // A fixed state (a board) may say it itself.
        e.stack_off.extend(off);
        if e.shared.is_empty() {
            e.shared = self.shared_counted(&e.containers);
        }
        for c in &mut e.containers {
            if let Some(port) = self.served_port(c) {
                c.told.port = Some(port);
            }
        }
        e
    }

    /// Looks at how far a name gets here (files read, and whether what serves the names lives) and keeps
    /// the answer in the engine's state, for the list and a container's page alike; the change to say when it moved.
    /// Called on [`Hub::refresh`]'s interval, which already wakes: it adds no timer. A fixed state says it itself.
    #[allow(clippy::disallowed_methods, reason = "the hub's discovery thread")]
    pub(super) fn look_names(&self) -> Option<crate::changed::Changed> {
        if !matches!(self.shared.o.engine, EngineSource::Socket(_)) {
            return None;
        }
        let here = self.shared.o.names_here;
        let (here, names) = (
            here(&self.shared.o.home),
            doze_names::peek(&self.shared.o.home),
        );
        let mut engine = lock(&self.shared.engine);
        // Both looked at, whichever moved.
        let moved = [
            engine.names_here(here),
            engine.name_addresses(&names, doze_names::Net::native()),
        ];
        moved.contains(&true).then_some(crate::changed::Changed {
            key: None,
            parts: crate::changed::Parts::ENGINE,
        })
    }

    /// The port of this machine that the stack of `c` serves it on, as its running daemon says; `None` with names on.
    fn served_port(&self, c: &Container) -> Option<u16> {
        let (stack, block) = doze_containers_view::verbs::stack_of(c)?;
        let view = if stack == doze_projects::shared::NAME {
            self.sharing()
        } else {
            self.stack(&self.stack_named(&stack)?)
        };
        let view = view.filter(|v| v.link.is_live())?;
        let its = view.instances.iter().find(|i| i.name == block)?;
        doze_containers_view::address::here(&its.address)
    }

    /// Whether the doze stack that owns `c` turned it off (`doze off <block>`), as its running daemon says.
    #[must_use]
    pub fn stack_off(&self, c: &Container) -> bool {
        let Some((stack, block)) = doze_containers_view::verbs::stack_of(c) else {
            return false;
        };
        let Some(key) = self.stack_named(&stack) else {
            return false;
        };
        self.stack(&key).is_some_and(|s| {
            s.instances
                .iter()
                .any(|i| i.name == block && i.disabled && !i.paused)
        })
    }

    fn engine_socket(&self) -> Result<&Path, String> {
        match &self.shared.o.engine {
            EngineSource::Socket(s) => Ok(s),
            EngineSource::Off | EngineSource::Fixed(_) => {
                Err("no containers engine is connected".to_owned())
            }
        }
    }

    /// Asks the engine for `ask` on `target` (a container's name; empty for the engine), on a connection of its
    /// own, and waits for its answer: call it off the UI thread. `force` is the person's yes to what the ask
    /// would stop. The answer's own changes arrive as events.
    ///
    /// # Errors
    /// The engine's refusal in its own words, or that nothing answers.
    pub fn engine_ask(&self, ask: Ask, target: &str, force: bool) -> Result<(), String> {
        self.engine_answer(op(ask, target, force)).map(|_| ())
    }

    /// `engine.warm`: how long the VM stays up after its last container stops (`None`: always). It wakes nothing; the
    /// engine keeps it and tells it as an event. Call it off the UI thread.
    ///
    /// # Errors
    /// The engine's refusal in its own words, or that nothing answers.
    pub fn engine_keep_warm(&self, secs: Option<u64>) -> Result<(), String> {
        self.engine_answer(Op::EngineWarm { secs }).map(|_| ())
    }

    /// The clean-up the Images page's card and Needs you's "Clean up" ask for: every image no container uses goes,
    /// every volume stays. The engine does it on the host, with the VM asleep or awake, and wakes nothing; it tells
    /// the images that went and the next dry run as events, so the card goes once nothing is left. Call it off the
    /// UI thread.
    ///
    /// # Errors
    /// The engine's refusal in its own words, or that nothing answers.
    pub fn engine_clean(&self) -> Result<doze_containers_client::control::DiskReclaimView, String> {
        match self.engine_answer(op(Ask::Clean, "", false))? {
            doze_containers_client::control::Answer::Reclaimed(went) => Ok(went),
            _ => Err("the engine answered the clean-up with something else".to_owned()),
        }
    }

    fn engine_answer(&self, op: Op) -> Result<doze_containers_client::control::Answer, String> {
        let socket = self.engine_socket()?;
        #[cfg(unix)]
        return socket::ask(socket, op);
        #[cfg(not(unix))]
        {
            let _ = (socket, op);
            Err("the containers engine does not run on this system".to_owned())
        }
    }

    /// Where `ask` on the container `target` goes when a doze stack owns it: `None` when it is the engine's to do;
    /// else the running stack whose daemon is asked, with the block and the verb, as the stack's own page asks it
    /// (`doze sleep <block>` in its folder), or, when doze is not running that stack, what to say (nothing is sent,
    /// and never to the engine behind the stack's back). Sleep is the stack's sleep, Stop its off; Start is its wake
    /// while it sleeps, and its on once its stack turned it off or it stopped. Remove is the engine's.
    #[must_use]
    pub fn stack_route(
        &self,
        ask: Ask,
        target: &str,
    ) -> Option<Result<(StackKey, doze_containers_view::stack::Routed), String>> {
        use doze_containers_client::control::ContainerPhase;
        use doze_containers_view::stack::{StackVerb, route};
        let c = lock(&self.shared.engine)
            .containers
            .iter()
            .find(|c| c.name == target)
            .cloned()?;
        let verb = match ask {
            Ask::Sleep => StackVerb::Sleep,
            Ask::Stop => StackVerb::Off,
            Ask::Start if c.phase == ContainerPhase::Asleep && !self.stack_off(&c) => {
                StackVerb::Wake
            }
            Ask::Start => StackVerb::On,
            _ => return None,
        };
        // Start of one that is up is the engine's (it was already running).
        if verb == StackVerb::On
            && matches!(
                c.phase,
                ContainerPhase::Running | ContainerPhase::Dozing | ContainerPhase::Waking
            )
        {
            return None;
        }
        let routed = route(&c, verb)?;
        Some(match self.stack_named(&routed.stack) {
            Some(key) => Ok((key, routed)),
            None => Err(routed.down_said()),
        })
    }

    /// Whose first start a sleep of the engine cuts ([`first_start::cut_by_the_engine`]).
    #[must_use]
    pub fn first_starts(&self) -> Vec<String> {
        first_start::cut_by_the_engine(&self.stacks(), self.sharing().as_ref())
    }

    /// `d`, the question before the container `name` is removed, saying so when that cuts the first start of a stack's block.
    #[must_use]
    pub fn tells_first_start(&self, name: &str, d: crate::act::Dialog) -> crate::act::Dialog {
        let Some(Ok((key, its))) = self.stack_route(Ask::Stop, name) else {
            return d;
        };
        let block = [its.block];
        let off = first_start::Doing::Services(doze_control::Verb::Off, &block);
        let cut = self.stack(&key).map(|st| first_start::cuts(&st, off));
        first_start::told(d, cut.unwrap_or_default())
    }

    /// Once the daemon of stack `key` said it did `verb` to its block `block`: a sleep or an off of one of its
    /// containers, read again in the engine (on a connection of its own; call it off the UI thread), and why it is not
    /// done when the engine still has it awake (`doze_containers_view::stack::Routed::not_done_said`). Anything
    /// else, or an engine that does not answer, is taken as done.
    ///
    /// # Errors
    /// What the app says of a sleep or an off the engine did not follow.
    pub fn stack_followed(
        &self,
        key: &StackKey,
        verb: doze_control::Verb,
        block: &str,
    ) -> Result<(), String> {
        use doze_containers_view::stack::StackVerb;
        let verb = match verb {
            doze_control::Verb::Sleep => StackVerb::Sleep,
            doze_control::Verb::Off => StackVerb::Off,
            _ => return Ok(()),
        };
        let Some(view) = self.stack(key) else {
            return Ok(());
        };
        // A daemon that follows the engine says each container block's phase; one from before it says none.
        let older = view
            .instances
            .iter()
            .any(|i| i.name == block && i.kind == "container" && i.container.is_empty());
        let stack = view.name;
        let known = lock(&self.shared.engine).containers.clone();
        let Ok(socket) = self.engine_socket() else {
            return Ok(());
        };
        #[cfg(unix)]
        let read = |name: &str| socket::inspect(socket, name);
        #[cfg(not(unix))]
        let read = |_: &str| -> Option<Container> {
            let _ = socket;
            None
        };
        match not_followed(&known, (&stack, block, older), verb, read) {
            Some(said) => Err(said),
            None => Ok(()),
        }
    }

    /// The running stack its daemon names `name`: what a container's label says owns it, so doze's own daemon for the
    /// shared containers is found too.
    #[must_use]
    pub fn stack_named(&self, name: &str) -> Option<StackKey> {
        self.stacks()
            .into_iter()
            .chain(self.sharing())
            .find(|s| s.running && s.name == name)
            .map(|s| s.key)
    }

    /// The name of the container `who`, given by its id or its name: what a fixed state knows it by.
    fn called(&self, who: &str) -> String {
        let e = lock(&self.shared.engine);
        let c = e.containers.iter().find(|c| c.id == who);
        c.map_or_else(|| who.to_owned(), |c| c.name.clone())
    }

    /// The last `tail` lines the container `who` (its id or its name) wrote, from the log the engine keeps (it wakes nothing): call it
    /// off the UI thread. A fixed state answers with the boards' lines.
    ///
    /// # Errors
    /// No engine, or its refusal in its own words.
    pub fn container_log(&self, who: &str, tail: u64) -> Result<LogRead, String> {
        match &self.shared.o.engine {
            EngineSource::Fixed(_) => Ok(LogRead {
                lines: crate::containers::fixtures::log(&self.called(who)),
                unread: None,
            }),
            EngineSource::Off => Err("no containers engine is connected".to_owned()),
            #[cfg(unix)]
            EngineSource::Socket(s) => {
                let framed = !lock(&self.shared.engine)
                    .containers
                    .iter()
                    .find(|c| c.name == who || c.id == who)
                    .is_some_and(|c| c.request.tty);
                socket::log(s, who, tail, framed)
            }
            #[cfg(not(unix))]
            EngineSource::Socket(_) => {
                let _ = tail;
                Err("the containers engine does not run on this system".to_owned())
            }
        }
    }

    /// The Engine page's Docker card, read from this machine (it runs `docker --version`): call it off the UI
    /// thread. A fixed state answers with the board's.
    #[cfg(unix)]
    #[must_use]
    pub fn docker_card(&self) -> crate::containers::tools::DockerCard {
        match &self.shared.o.engine {
            EngineSource::Fixed(_) => crate::containers::fixtures::docker(),
            EngineSource::Off | EngineSource::Socket(_) => {
                crate::containers::tools::read_docker(&self.shared.o.home)
            }
        }
    }

    /// Where docker points, for the status line: read from this machine without running a program (call it off
    /// the UI thread). A fixed state answers with the board's; no engine source, with nothing.
    #[cfg(unix)]
    #[must_use]
    pub fn docker_pointing(&self) -> Option<doze_containers_view::docker::Docker> {
        match &self.shared.o.engine {
            EngineSource::Fixed(_) => Some(crate::containers::fixtures::docker_facts()),
            EngineSource::Off => None,
            EngineSource::Socket(_) => {
                Some(crate::containers::tools::read_pointing(&self.shared.o.home))
            }
        }
    }

    /// The front doors that installed the engine under the doze home (`dzc`, `doze`), from the engine's own
    /// install record: one file read (call it off the UI thread). A fixed state and no engine source: none.
    #[cfg(unix)]
    #[must_use]
    pub fn engine_doors(&self) -> Vec<String> {
        match &self.shared.o.engine {
            EngineSource::Fixed(_) | EngineSource::Off => Vec::new(),
            EngineSource::Socket(_) => doze_containers_cli::engine_doors(&self.shared.o.home),
        }
    }

    /// Runs one of the Engine page's tools (`doze containers doctor`, `doze containers engine logs`) as the CLI would,
    /// for this program at `version`: call it off the UI thread. A fixed state runs nothing and says so.
    #[cfg(unix)]
    #[must_use]
    pub fn engine_tool(
        &self,
        tool: crate::containers::tools::Tool,
        version: &str,
    ) -> crate::containers::tools::Said {
        match &self.shared.o.engine {
            EngineSource::Fixed(_) => crate::containers::tools::Said {
                tool,
                ok: true,
                text: format!("(a fixture: `doze containers {}` was not run)", tool.word()),
            },
            EngineSource::Off | EngineSource::Socket(_) => {
                crate::containers::tools::run(tool, &self.shared.o.home, version)
            }
        }
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
