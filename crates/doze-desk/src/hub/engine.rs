//! The engine hub: the app's one view of the containers engine. A thread follows the engine's `events` and
//! folds them into an [`EngineState`]; a second samples `stats` while a window shows; a person's asks go on a
//! short-lived connection of their own.
//!
//! The app never wakes the engine by looking. Everything read here is from what the engine keeps
//! (`engine.status`, `container.list`, `image.list`, `volume.list`, `disk.usage`, a dry `disk.reclaim`, `events`,
//! `stats`), none of which wakes the VM. Only [`Hub::engine_ask`] (a person asked) and [`Hub::engine_hint`] (the
//! Containers tab was opened: a hint) send anything that does.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use doze_containers_client::control::Op;

use super::{Hub, Shared};
use crate::containers::{Ask, EngineState};
use crate::stack::lock;
use doze_projects::StackKey;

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
    /// The engine's control socket under the doze home `home`, where its daemon listens.
    #[must_use]
    pub fn under(home: &Path) -> EngineSource {
        let dirs = doze_containers_client::dirs::Dirs::under(home, &std::env::temp_dir());
        EngineSource::Socket(doze_containers_client::socket(&dirs.run))
    }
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
        Ask::Sleep => Op::ContainerSleep { container },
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
        lock(&self.shared.engine).clone()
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
        let socket = self.engine_socket()?;
        let op = op(ask, target, force);
        #[cfg(unix)]
        return socket::ask(&self.shared, socket, op);
        #[cfg(not(unix))]
        {
            let _ = (socket, op);
            Err("the containers engine does not run on this system".to_owned())
        }
    }

    /// Where `ask` on the container `target` goes when a doze stack owns it: `None` when it is the engine's to do;
    /// else the running stack whose daemon is asked, with the block and the verb, as the stack's own page asks it
    /// (`doze sleep <block>` in its folder), or, when doze is not running that stack, what to say (nothing is sent,
    /// and never to the engine behind the stack's back).
    #[must_use]
    pub fn stack_route(
        &self,
        ask: Ask,
        target: &str,
    ) -> Option<Result<(StackKey, doze_containers_view::stack::Routed), String>> {
        let verb = ask.stack_verb()?;
        let routed = lock(&self.shared.engine)
            .containers
            .iter()
            .find(|c| c.name == target)
            .and_then(|c| doze_containers_view::stack::route(c, verb))?;
        Some(match self.stack_named(&routed.stack) {
            Some(key) => Ok((key, routed)),
            None => Err(routed.down_said()),
        })
    }

    /// The running stack its daemon names `name`.
    #[must_use]
    pub fn stack_named(&self, name: &str) -> Option<StackKey> {
        self.stacks()
            .into_iter()
            .find(|s| s.running && s.name == name)
            .map(|s| s.key)
    }

    /// The last `tail` lines the container `name` wrote, from the log the engine keeps (it wakes nothing): call it
    /// off the UI thread. A fixed state answers with the boards' lines.
    ///
    /// # Errors
    /// No engine, or its refusal in its own words.
    pub fn container_log(&self, name: &str, tail: u64) -> Result<Vec<String>, String> {
        match &self.shared.o.engine {
            EngineSource::Fixed(_) => Ok(crate::containers::fixtures::log(name)),
            EngineSource::Off => Err("no containers engine is connected".to_owned()),
            #[cfg(unix)]
            EngineSource::Socket(s) => {
                let framed = !lock(&self.shared.engine)
                    .containers
                    .iter()
                    .find(|c| c.name == name)
                    .is_some_and(|c| c.request.tty);
                socket::log(s, name, tail, framed)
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

    /// The Containers tab was opened: wake the engine early if it sleeps and holds containers, so that it is
    /// ready by the time a person clicks. A hint: it waits for nothing and says nothing if it fails.
    pub fn engine_hint(&self) {
        let asleep_with_containers = {
            let state = lock(&self.shared.engine);
            !state.containers.is_empty()
                && state
                    .engine
                    .as_ref()
                    .is_some_and(|v| v.vm == doze_containers_client::control::VmPhase::Asleep)
        };
        if !asleep_with_containers {
            return;
        }
        let hub = self.clone();
        let _ = thread::Builder::new()
            .name("doze-desk engine hint".into())
            .spawn(move || {
                let _ = hub.engine_ask(Ask::WakeEngine, "", false);
            });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;
    use crate::containers::fixtures::{day, evening};
    use crate::hub::Options;

    fn hub(engine: EngineSource) -> Hub {
        let mut o = Options::new(std::env::temp_dir().join("doze-desk-no-home"));
        o.engine = engine;
        Hub::new(o)
    }

    #[test]
    fn a_fixed_state_is_what_pages_read_and_nothing_is_asked_of_it() {
        let h = hub(EngineSource::Fixed(Box::new(day())));
        assert_eq!(h.engine(), day());
        assert_eq!(
            h.engine_ask(Ask::Stop, "blog-db-1", false).unwrap_err(),
            "no containers engine is connected"
        );
        h.engine_hint();
        assert_eq!(hub(EngineSource::Off).engine(), EngineState::default());
    }

    #[cfg(unix)]
    #[test]
    fn the_hub_dials_only_a_daemon_that_already_runs() {
        let run = std::env::temp_dir().join(format!("doze-desk-lock-{}", std::process::id()));
        std::fs::create_dir_all(&run).unwrap();
        let socket = run.join("engine.sock");
        use super::socket::daemon_runs;
        use crate::containers::Reach;
        assert!(!daemon_runs(&socket), "no lock file: no daemon");
        let held = std::fs::File::create(run.join("daemon.lock")).unwrap();
        assert!(
            !daemon_runs(&socket),
            "a lock nobody holds is a daemon that went"
        );
        held.try_lock().unwrap();
        assert!(daemon_runs(&socket));
        assert!(daemon_runs(&socket), "looking does not take the lock");
        held.unlock().unwrap();
        assert!(!daemon_runs(&socket));
        // A socket with a listener and no daemon behind it (launchd's) is never connected to.
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut o = Options::new(run.join("home"));
        o.engine = EngineSource::Socket(socket.clone());
        let h = Hub::start(o);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(
            listener.accept().is_err(),
            "the hub connected to a socket no daemon serves"
        );
        // Set up (a socket there) and not running.
        assert_eq!(h.engine().reach, Reach::Stopped);
        drop(h);
        // No socket at all: no engine is set up.
        drop(listener);
        std::fs::remove_file(&socket).unwrap();
        let mut o = Options::new(run.join("home"));
        o.engine = EngineSource::Socket(socket.clone());
        let h = Hub::start(o);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(h.engine().reach, Reach::NoEngine);
        drop(h);
        let _ = std::fs::remove_dir_all(&run);
    }

    #[test]
    fn each_ask_is_one_operation_and_none_of_the_reads_is_a_wake() {
        assert_eq!(
            op(Ask::Start, "pg", false),
            Op::ContainerStart {
                container: "pg".into()
            }
        );
        assert_eq!(
            op(Ask::SleepEngine, "", true),
            Op::EngineStop {
                force: true,
                exit: false
            }
        );
        assert_eq!(
            op(Ask::Clean, "", false),
            Op::DiskReclaim {
                dry_run: false,
                volumes: false
            }
        );
        assert_eq!(op(Ask::WakeEngine, "", false), Op::EngineWake);
        assert_eq!(
            op(Ask::Sleep, "web", false),
            Op::ContainerSleep {
                container: "web".into()
            }
        );
        let evening = evening();
        assert!(evening.engine.is_some());
    }

    /// A stack's container's Sleep and Wake are its stack's: with doze not running the stack, said and not sent; a
    /// container of its own, a Compose one, and a stack's Stop are the engine's.
    #[test]
    fn a_stacks_sleep_and_wake_are_routed_to_its_stack_and_the_rest_to_the_engine() {
        let mut state = day();
        let mut asleep = crate::containers::fixtures::stack::post_mail(true).unwrap();
        asleep.name = "post-mail-asleep".into();
        state
            .containers
            .push(crate::containers::fixtures::stack::post_mail(false).unwrap());
        state.containers.push(asleep);
        let h = hub(EngineSource::Fixed(Box::new(state)));
        let down = "post-mail belongs to the stack post, and doze is not running it: nothing was sent. In post's folder: doze up";
        assert_eq!(
            h.stack_route(Ask::Sleep, "post-mail"),
            Some(Err(down.to_owned()))
        );
        assert_eq!(
            h.stack_route(Ask::Start, "post-mail"),
            None,
            "awake: no wake to route"
        );
        assert!(matches!(
            h.stack_route(Ask::Start, "post-mail-asleep"),
            Some(Err(_))
        ));
        for (ask, name) in [
            (Ask::Stop, "post-mail"),
            (Ask::Remove, "post-mail"),
            (Ask::Sleep, "happy_kare"),
            (Ask::Sleep, "blog-web-1"),
            (Ask::Start, "blog-db-1"),
            (Ask::Sleep, "nobody"),
        ] {
            assert_eq!(h.stack_route(ask, name), None, "{ask:?} {name}");
        }
    }
}
