//! The commands, one file per verb. Reads (the list, `status`, `disk`, `doctor --quick`) never wake the VM: they
//! answer from the engine's stored state. Without an engine every command that needs one exits 10 with the fix.

mod begins;
mod between_tries;
mod carry;
mod clean;
mod client;
mod default;
mod docker;
mod doctor;
mod ending;
mod engine_set;
mod engines_word;
mod env;
mod env_file;
mod frames;
#[cfg(test)]
mod ids_tests;
#[cfg(test)]
mod inspect_tests;
mod install;
mod install_plan;
mod kill;
#[cfg(test)]
mod kill_tests;
mod launchd_plan;
pub(crate) mod leaving;
mod left_volumes;
mod limits;
mod list;
mod live;
mod logs;
mod losses;
mod mac;
mod mac_first;
#[cfg(target_os = "macos")]
mod mac_names;
mod moment;
mod names;
mod networks;
#[cfg(test)]
mod notices_tests;
mod of_doze;
mod open;
mod pin;
mod power;
mod request;
mod rmi;
mod run;
#[cfg(test)]
mod scripted;
mod settings;
mod shared;
#[cfg(test)]
mod silent_engine_tests;
mod since;
mod sleep;
mod stacked;
mod status;
mod stream;
mod top;
mod uninstall;
mod users;
mod verbs;
mod volumes;
mod volumes_of;
pub(crate) mod wait;
mod warm;
mod way_out;

pub(crate) use install_plan::quote;

use crate::Io;
use crate::Teller;
use crate::args::{Containers, ContainersCmd, EngineCmd};
use crate::out::{self, Mode, Outcome};
use doze_containers_view::Container;
use doze_containers_view::engine::StopVerb;
use doze_containers_view::shared::SharedAct;
use doze_containers_view::{Invocation, Line, problem};

/// What is said of containers beside the engine's view: by the doze that runs each one's stack, and by the registry of
/// names (whether each one's name has an address of its own).
fn teller(x: &Run<'_, '_>) -> Teller {
    let (doze, home) = (x.io.host.teller(), x.io.home.clone());
    std::sync::Arc::new(move |all| {
        doze(all);
        doze_containers_view::addresses(
            all,
            &doze_names::peek::peek(&home),
            doze_names::Net::native(),
        );
    })
}

/// `all`, with that said of each.
fn told(x: &Run<'_, '_>, mut all: Vec<Container>) -> Vec<Container> {
    teller(x)(&mut all);
    all
}

/// The same of one container.
fn tell(x: &Run<'_, '_>, c: &mut Container) {
    teller(x)(std::slice::from_mut(c));
}

/// One run: its surroundings, how it prints, and the front door it came through.
pub(crate) struct Run<'a, 'b> {
    pub io: &'a mut Io<'b>,
    pub mode: &'a Mode,
    pub inv: &'a Invocation,
}

/// A client program run in its container (`crate::client_inside`).
pub(crate) use client::client_inside;
/// Docker's side of this machine and what `default` would do (`crate::docker_side`).
pub(crate) use docker::side as docker_side;
pub(crate) use docker::spots as docker_spots;
/// Where the engine's program is (`place::down` names it in the fix on a Mac).
pub(crate) use doctor::program as engine_program;
pub(crate) use engine_set::{engines, is_set, whose};

/// Whether `default` took the default socket for the engine under `home`: its record is there, so `default --undo`
/// has something to give back (`crate::default_taken`).
pub(crate) fn default_taken(home: &std::path::Path) -> bool {
    default::record_path(home).exists()
}

/// The front doors that installed the engine under `home` (`dzc`, `doze`), the latest last (`crate::engine_doors`).
pub(crate) fn engine_doors(home: &std::path::Path) -> Vec<String> {
    engine_set::State::read(&engine_set::engines(home))
        .doors
        .into_iter()
        .map(|d| d.program)
        .collect()
}

pub(crate) fn dispatch(x: &mut Run<'_, '_>, c: &Containers) -> Outcome {
    let installing = matches!(
        c.command,
        Some(ContainersCmd::Install(_) | ContainersCmd::Uninstall(_))
    );
    if cfg!(target_os = "macos") && !installing {
        match mac_first::first_run(x) {
            Some(Ok(())) => {
                let said = x
                    .mode
                    .err()
                    .line(&doze_containers_view::activation::set_up());
                let _ = writeln!(x.io.err, "  {said}");
                #[cfg(target_os = "macos")]
                if let Some(hint) = mac_names::hint(x) {
                    let _ = writeln!(x.io.err, "  {}", x.mode.err().line(&hint));
                }
                let _ = writeln!(x.io.err);
            }
            Some(Err(why)) => {
                let _ = writeln!(
                    x.io.err,
                    "{}",
                    doze_containers_view::activation::not_set_up(&why, x.inv)
                );
            }
            None => {
                if let Some(note) = mac::repair(x) {
                    let _ = writeln!(x.io.err, "{note}");
                }
            }
        }
    }
    let outcome = verb(x, c);
    if cfg!(target_os = "macos")
        && matches!(c.command, Some(ContainersCmd::Engine(EngineCmd::Stop(_))))
        && outcome.is_ok()
        && let Some(said) = mac::settle(x)
    {
        let _ = writeln!(x.io.err, "{said}");
    }
    outcome
}

fn verb(x: &mut Run<'_, '_>, c: &Containers) -> Outcome {
    match &c.command {
        None => list::run(x, c.all),
        Some(cmd) if c.all => Err(problem::all_with_a_verb(cmd.name(), x.inv)),
        Some(ContainersCmd::Run(r)) => run::run(x, r),
        Some(ContainersCmd::Ps(p)) => list::run(x, p.all),
        Some(ContainersCmd::Logs(l)) => stream::logs(x, l),
        Some(ContainersCmd::Exec(e)) => stream::exec(x, e),
        Some(ContainersCmd::Start(n)) => verbs::start(x, n),
        Some(ContainersCmd::Stop(s)) => verbs::stop(x, s),
        Some(ContainersCmd::Restart(s)) => verbs::restart(x, s),
        Some(ContainersCmd::Off(s)) => shared::only(x, SharedAct::Off, s),
        Some(ContainersCmd::On(s)) => shared::only(x, SharedAct::On, s),
        Some(ContainersCmd::Reset(s)) => shared::only(x, SharedAct::Reset, s),
        Some(ContainersCmd::Rm(r)) => verbs::rm(x, r),
        Some(ContainersCmd::Kill(k)) => kill::kill(x, k),
        Some(ContainersCmd::Rmi(i)) => rmi::rmi(x, i),
        Some(ContainersCmd::Pull(p)) => verbs::pull(x, p),
        Some(ContainersCmd::Images) => verbs::images(x),
        Some(ContainersCmd::Volume(v)) => volumes::run(x, v),
        Some(ContainersCmd::Inspect(i)) => verbs::inspect(x, &i.names),
        Some(ContainersCmd::Engine(e)) => engine(x, e),
        Some(ContainersCmd::Status(w)) => status::run(x, w.watch),
        Some(ContainersCmd::Settings(s)) => settings::run(x, s),
        Some(ContainersCmd::Names) => names::run(x),
        Some(ContainersCmd::Wake) => power::wake(x),
        Some(ContainersCmd::Sleep(s)) => sleep::run(x, s),
        Some(ContainersCmd::Doctor(d)) if d.docker => {
            Ok(out::Done::ok(crate::render::checks::Matrix))
        }
        Some(ContainersCmd::Doctor(d)) => doctor::run(x, d.quick),
        Some(ContainersCmd::Disk) => clean::disk(x),
        Some(ContainersCmd::Clean(cl)) => clean::clean(x, cl),
        Some(ContainersCmd::Env(e)) => env::env(x, e.host),
        Some(ContainersCmd::ShellInit(s)) => env::shell_init(x, s.shell),
        Some(ContainersCmd::Context(a)) => env::context(x, a),
        Some(ContainersCmd::Default(d)) => default::run(x, d),
        Some(ContainersCmd::Install(i)) => install::install(x, i),
        Some(ContainersCmd::Uninstall(u)) => uninstall::uninstall(x, u),
        Some(ContainersCmd::Top) => top::run(x),
        Some(ContainersCmd::Open(o)) => open::run(x, &o.container, o.url),
    }
}

/// `engine status|start|stop|logs|warm`: the engine itself.
fn engine(x: &mut Run<'_, '_>, e: &EngineCmd) -> Outcome {
    match e {
        EngineCmd::Status(w) => status::run(x, w.watch),
        EngineCmd::Start => power::wake(x),
        EngineCmd::Stop(f) => power::stop(x, f.force, StopVerb::Stop),
        EngineCmd::Logs(l) => logs::run(x, l),
        EngineCmd::Warm(w) => warm::run(x, w.time.as_deref()),
    }
}

impl Run<'_, '_> {
    /// Whether a person can be asked: input and stderr are terminals, no `CI`, no `DOZE_NO_INPUT`, a person's
    /// output mode, not `-q`. No prompt ever appears otherwise.
    pub(crate) fn can_ask(&self) -> bool {
        self.io.term.stdin
            && self.io.term.stderr
            && self.io.var("CI").is_none()
            && self.io.var("DOZE_NO_INPUT").is_none()
            && !self.mode.v2
            && !self.mode.quiet
    }

    fn say(&mut self, lines: &[Line], question: &str) {
        let p = self.mode.err();
        let _ = write!(self.io.err, "{}  {question}", p.block(lines));
        let _ = self.io.err.flush();
    }

    /// Says `lines`, then asks `question` (default No); `None` when no one can be asked.
    pub(crate) fn confirm(&mut self, lines: &[Line], question: &str) -> Option<bool> {
        if !self.can_ask() {
            return None;
        }
        self.say(lines, &format!("{question} [y/N] "));
        Some(self.io.host.ask().unwrap_or(false))
    }

    /// Says `lines`, then asks for `word` typed (for what cannot be got back); `None` when no one can be asked.
    pub(crate) fn typed(&mut self, lines: &[Line], question: &Line, word: &str) -> Option<bool> {
        if !self.can_ask() {
            return None;
        }
        let question = self.mode.err().line(question);
        self.say(lines, &question);
        Some(self.io.host.read_line().is_some_and(|l| l.trim() == word))
    }

    /// Now, in milliseconds since the epoch, from the run's clock (a test's stands still).
    pub(crate) fn now_ms(&self) -> u64 {
        self.io
            .host
            .now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    }

    /// The person's home directory, for paths said with `~`.
    pub(crate) fn person_home(&self) -> Option<String> {
        self.io.var("HOME")
    }
}
