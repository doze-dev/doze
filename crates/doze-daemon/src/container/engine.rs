//! The engine's side of a container block, as blocking calls over its control protocol: where it answers, and
//! [`ensure`], which makes a container ready to start (image, volumes, the container) without starting it.

use super::first_start::{FirstStart, Ran, VOLUME_LABEL};
pub use super::image::AnyDoes;
use super::image::{self, There};
use super::request::{Private, SPEC_LABEL, Want};
use super::usage::Sampled;
use doze_containers_client::patience::Silent;
use doze_containers_client::{Client, ConnectError};
use doze_containers_proto::control::{Answer, ContainerPhase, ContainerView, Op, VolumeView};
use doze_containers_proto::{ErrorCode, Fault};
use doze_containers_view::problem::{Down, engine_down, start_engine};
use doze_containers_view::{Invocation, Os};
use doze_order::{Distinct, Keyed, Order};
use doze_runspec::HostPort;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The name this daemon gives itself in the engine's hello (the engine's log and `who` say it).
pub const CLIENT: &str = "doze stack";

/// The least the engine takes for a sample.
const SAMPLE_MS: u32 = 250;
/// How long a sample is waited for.
const SAMPLE_WITHIN: Duration = Duration::from_secs(2);

/// What a ready container is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub id: String,
    /// Where its ports are published on 127.0.0.1: there doze's front sends connections.
    pub private: Private,
}

/// How long an engine that runs may take to say hello to a daemon: longer than a person waits, for a wake that fails is
/// worse than one that is late on a machine with much to do.
const HELLO_WITHIN: Duration = Duration::from_secs(10);

/// How long a look at one container may take, that is made again if need be (`look_again.rs`): a verb looks before it acts,
/// and then has the whole time above.
const LOOK_WITHIN: Duration = Duration::from_secs(3);

/// Connects to do something, saying who asks: a start or a stop has all of its own patience, whoever waited in vain a moment
/// ago. What it then asks is waited for as the engine's client does (`doze_containers_client::patience`): an engine that
/// hangs is told from one at work.
pub fn connect(socket: &Path) -> Result<Client, String> {
    connected(greeted(socket))
}

/// [`connect`], for one who tells the ways apart in which that fails.
pub(super) fn greeted(socket: &Path) -> Result<Client, ConnectError> {
    doze_os::task::may_wait_for("the containers engine");
    let limit = doze_containers_client::patience::hello_within(socket, HELLO_WITHIN);
    noted(
        socket,
        Client::greeted_within(socket, CLIENT, env!("CARGO_PKG_VERSION"), limit),
    )
}

/// [`connect`], for a look at one container after the other, which decides nothing: all of them wait for a silent engine
/// once.
fn connect_to_look(socket: &Path) -> Result<Client, String> {
    match just_silent(socket) {
        Some(silent) => connected(Err(ConnectError::Silent(silent))),
        None => connect_within(socket, LOOK_WITHIN),
    }
}

/// Keeps whether the engine greeted.
fn noted(socket: &Path, made: Result<Client, ConnectError>) -> Result<Client, ConnectError> {
    match &made {
        Ok(_) => {
            crate::lock(&SILENT).take_if(|(at, ..)| at == socket);
        }
        Err(ConnectError::Silent(silent)) => was_silent(socket, silent),
        Err(_) => {}
    }
    made
}

/// For the looks that follow. Not of a sample, which gives up at a pause that says nothing of the engine.
fn was_silent(socket: &Path, silent: &Silent) {
    if silent.waited >= LOOK_WITHIN {
        *crate::lock(&SILENT) = Some((socket.to_owned(), Instant::now(), silent.clone()));
    }
}

/// What is said of an engine that was given `within` in all, greeting and answers, and did not say all it was asked.
pub(crate) fn not_in_time(socket: &Path, within: Duration) -> String {
    let silent = ConnectError::Silent(Silent::at(socket, within));
    connected(Err(silent)).err().unwrap_or_default()
}

/// What is said of an engine that does not greet within `limit`; `None`: it does, or there is none.
pub(crate) fn silent(socket: &Path, limit: Duration) -> Option<String> {
    let made = Client::greeted_within(socket, "doze status", env!("CARGO_PKG_VERSION"), limit);
    let silent = matches!(made, Err(ConnectError::Silent(_)));
    silent.then(|| connected(made).err()).flatten()
}

/// The engine that was silent last, and when.
static SILENT: Mutex<Option<(PathBuf, Instant, Silent)>> = Mutex::new(None);
/// How long no look waits for it again.
const NOT_AGAIN_WITHIN: Duration = Duration::from_secs(2);

fn just_silent(socket: &Path) -> Option<Silent> {
    let last = crate::lock(&SILENT);
    let (at, when, silent) = last.as_ref()?;
    (at == socket && when.elapsed() < NOT_AGAIN_WITHIN).then(|| silent.clone())
}

/// The same, but a call the engine says nothing to for `limit` fails.
pub fn connect_within(socket: &Path, limit: Duration) -> Result<Client, String> {
    doze_os::task::may_wait_for("the containers engine");
    let version = env!("CARGO_PKG_VERSION");
    connected(noted(
        socket,
        Client::connect_within(socket, CLIENT, version, limit),
    ))
}

/// The same, but only until the engine has answered at all: what it is then asked has all its time.
pub(super) fn connect_greeted(socket: &Path, limit: Duration) -> Result<Client, String> {
    doze_os::task::may_wait_for("the containers engine");
    let version = env!("CARGO_PKG_VERSION");
    connected(noted(
        socket,
        Client::greeted_within(socket, CLIENT, version, limit),
    ))
}

pub(super) fn connected(made: Result<Client, ConnectError>) -> Result<Client, String> {
    made.map_err(|e| match e {
        ConnectError::NoEngine { socket, why } => {
            let found = Down::found(&socket, &why, doze_os::privilege::joined_since);
            let (at, inv) = (socket.display().to_string(), Invocation::doze());
            let start = start_engine(Os::here(), None, "", &inv);
            engine_down(&at, &found, Os::here(), &start, true).line()
        }
        // On a line of its own, as who shows it wants it.
        ConnectError::Silent(silent) => format!("{silent}\nfix: {}", silent.fix()),
        e => format!("the containers engine: {e}"),
    })
}

/// The container `want` describes, ready to start: the one there if it was made from the same block, else made
/// again (its volumes are kept, the unnamed ones too). The image is pulled only when it is missing. `first` notes what a
/// volume made here is first filled with, `noted` what became of its volumes, and `any` whether an image for another
/// platform does.
pub fn ensure(
    socket: &Path,
    want: &Want,
    first: &FirstStart,
    noted: &Mutex<super::Volumes>,
    any: &AnyDoes,
) -> Result<Prepared, String> {
    let mut c = connect(socket)?;
    super::create::refused(&mut c, first, noted)?;
    let old = inspect(&mut c, &want.container)?;
    if let Some(v) = &old
        && let Some(who) = want.container_elses(&v.request.labels)
    {
        return Err(who.refusal("container", &v.name));
    }
    if let Some(v) = &old
        && is_made_from(&mut c, want, v, any)?
    {
        super::kept::settle(first.folder(), v)?;
        super::last::note(first.folder(), want, v, &[]);
        super::create::unnamed(want, v, first)?;
        return Ok(Prepared {
            private: published(v, want),
            id: v.id.clone(),
        });
    }
    // It is there, unless somebody deleted it since `provide`.
    has_or_pulls(&mut c, socket, want, (any, drop))?;
    let (id, private) = super::create::create(&mut c, want, old, first, (noted, any))?;
    Ok(Prepared { id, private })
}

/// Whether the container `v` is of the block as it is now, so that [`ensure`] leaves it as it is.
pub(super) fn is_its(socket: &Path, want: &Want, v: &ContainerView, any: &AnyDoes) -> bool {
    want.container_elses(&v.request.labels).is_none()
        && connect(socket).is_ok_and(|mut c| is_made_from(&mut c, want, v, any).unwrap_or(false))
}

fn has_or_pulls(
    c: &mut Client,
    socket: &Path,
    want: &Want,
    (any, says): (&AnyDoes, impl FnMut(String)),
) -> Result<(), String> {
    let there = image::there(c, want, any)?;
    if there == There::Its {
        return Ok(());
    }
    match super::pull::pull(c, socket, want, says) {
        Ok(platform) => {
            any.is(want.request.platform.is_none() && !image::is_this_machines(&platform));
            Ok(())
        }
        Err(why) if there == There::Another => {
            crate::say::say(format_args!(
                "container {}: it runs on the image of {} that is here, which is for another platform: {why}",
                want.block, want.image
            ));
            any.is(true);
            Ok(())
        }
        Err(why) => Err(why),
    }
}

/// Whether the container `v` is of this block, as it is now. One of a block that says no platform is, whatever it was made
/// from.
fn is_made_from(
    c: &mut Client,
    want: &Want,
    v: &ContainerView,
    any: &AnyDoes,
) -> Result<bool, String> {
    Ok(
        v.request.labels.get(SPEC_LABEL) == Some(&want.fingerprint())
            && (want.request.platform.is_none() || image::made_right(c, want, v, any)?),
    )
}

/// The image of `want` in the engine, pulled when it is missing; `says` is told how far it is. It holds nothing, and two
/// at once are no harm. `any` is told whether one for another platform does.
pub fn provide(
    socket: &Path,
    want: &Want,
    (any, says): (&AnyDoes, impl FnMut(String)),
) -> Result<(), String> {
    has_or_pulls(&mut connect(socket)?, socket, want, (any, says))
}

/// Whether [`ensure`] would have to pull the image: it is missing, and so is a container made from this block.
pub(super) fn needs_image(socket: &Path, want: &Want, any: &AnyDoes) -> Result<bool, String> {
    let mut c = connect(socket)?;
    let there = inspect(&mut c, &want.container)?;
    let made = match &there {
        Some(v) => is_made_from(&mut c, want, v, any)?,
        None => false,
    };
    Ok(!made && image::there(&mut c, want, any)? != There::Its)
}

/// The volumes of `want` in the engine, made when missing, as [`ensure`] would.
pub(super) fn provide_volumes(
    socket: &Path,
    want: &Want,
    first: &FirstStart,
    noted: &Mutex<super::Volumes>,
) -> Result<(), String> {
    if want.volumes.is_empty() {
        return Ok(());
    }
    super::create::volumes(&mut connect(socket)?, want, first, noted).map(drop)
}

/// The container `old`, made from an older block, stopped and removed; its volumes stay. One that does not stop is not
/// removed: that would kill a database in the middle of a write.
pub(super) fn stop_old(c: &mut Client, old: ContainerView) -> Result<(), String> {
    super::first_moments::over(c, &old);
    let id = old.id;
    let stop = Op::ContainerStop {
        container: id.clone(),
        grace_secs: None,
    };
    match c.call(stop) {
        Err(f) if !matches!(f.code, ErrorCode::Unchanged | ErrorCode::NotFound) => {
            return Err(said("stopping the container made from an older block", &f));
        }
        _ => {}
    }
    c.call(Op::ContainerRemove {
        container: id,
        force: true,
        volumes: false,
    })
    .map(drop)
    .map_err(|f| said("removing the container made from an older block", &f))
}

/// What the engine has by the names of `want`: its container and its volumes, whoever made them. One that says nothing
/// for `limit` fails.
pub(super) fn find(
    socket: &Path,
    want: &Want,
    limit: Duration,
) -> Result<super::reset::Has, String> {
    let mut c = connect_within(socket, limit)?;
    let containers = inspect(&mut c, &want.container)?.into_iter().collect();
    let mut volumes = Vec::new();
    if !want.volumes.is_empty() {
        volumes = all_volumes(&mut c)?;
        volumes.retain(|v| want.volumes.contains(&v.name));
    }
    Ok(super::reset::Has {
        containers,
        volumes,
    })
}

/// The container of the name of `want`, whoever made it.
pub(super) fn found(socket: &Path, want: &Want) -> Result<Option<ContainerView>, String> {
    inspect(&mut connect(socket)?, &want.container)
}

/// [`found`], for a look that decides nothing ([`connect_to_look`]).
pub(super) fn glimpsed(socket: &Path, want: &Want) -> Result<Option<ContainerView>, String> {
    inspect(&mut connect_to_look(socket)?, &want.container)
}

/// The container named `name`, if there is one.
pub fn inspect(c: &mut Client, name: &str) -> Result<Option<ContainerView>, String> {
    match c.call(Op::ContainerInspect {
        container: name.to_owned(),
    }) {
        Ok(Answer::Container(v)) => Ok(Some(*v)),
        Ok(_) => Err("the engine answered container.inspect with something else".into()),
        Err(f) if f.code == ErrorCode::NotFound => Ok(None),
        Err(f) => {
            // It greets, and hangs after that: who asks for the next container need not wait to learn it.
            if let Some((socket, silent)) = c.went_silent() {
                was_silent(socket, silent);
            }
            Err(said("looking for it", &f))
        }
    }
}

/// Whether the engine says that it has no container with this `id`. One that is not there, or refuses, says nothing of it.
///
/// # Errors
/// It runs and is silent: a start would only wait for the same silence once more.
pub(super) fn is_gone(socket: &Path, id: &str) -> Result<bool, String> {
    let mut c = match greeted(socket) {
        Ok(c) => c,
        Err(silent @ ConnectError::Silent(_)) => return connected(Err(silent)).map(|_| false),
        Err(_) => return Ok(false),
    };
    match inspect(&mut c, id) {
        Err(why) if c.went_silent().is_some() => Err(why),
        there => Ok(matches!(there, Ok(None))),
    }
}

/// What the engine says of container `name` now.
pub fn look(socket: &Path, name: &str) -> Result<super::truth::Heard, String> {
    let mut c = connect(socket)?;
    Ok(super::truth::Heard::of_view(
        inspect(&mut c, name)?.as_ref(),
    ))
}

/// Container `name` stopped if the engine has it up, awake or asleep (its daemon took it out of the run, or is
/// going): a stop of a sleeper ends nothing, it only says it is stopped and lets its ports go, so no connection to
/// them wakes it behind the stack's back. One stopped or gone is left.
pub fn stop_if_up(socket: &Path, name: &str) -> Result<(), String> {
    stop_if(socket, name, None, |_| true)
}

/// [`stop_if_up`], but only one that `is_its`: who it belongs to is told by the same answer that says it is up. With
/// `grace_secs` it is killed that long after it was asked to end, instead of after its own stop time.
///
/// # Errors
/// As [`stop_if_up`].
pub(crate) fn stop_if(
    socket: &Path,
    name: &str,
    grace_secs: Option<u32>,
    is_its: impl Fn(&ContainerView) -> bool,
) -> Result<(), String> {
    let mut c = connect(socket)?;
    match inspect(&mut c, name)? {
        // Whoever names a time is in a hurry, and has it killed soon after.
        Some(v) if is_up(&v) && is_its(&v) && grace_secs.is_none() => {
            super::first_moments::over(&mut c, &v);
        }
        Some(v) if is_up(&v) && is_its(&v) => {}
        _ => return Ok(()),
    }
    match c.call(Op::ContainerStop {
        container: name.to_owned(),
        grace_secs,
    }) {
        Ok(_) => Ok(()),
        Err(f) if matches!(f.code, ErrorCode::Unchanged | ErrorCode::NotFound) => Ok(()),
        Err(f) => Err(said(&format!("stopping {name}"), &f)),
    }
}

/// Kills what runs in the container `name` when that `is_its`, also while it is being stopped. Not while it is being put to sleep: its
/// record says asleep from the first moment, and the engine kills none that sleeps.
///
/// # Errors
/// The engine does not say that it did.
pub(super) fn kill_if(
    socket: &Path,
    name: &str,
    is_its: impl Fn(&ContainerView) -> bool,
) -> Result<(), String> {
    let mut c = connect(socket)?;
    match inspect(&mut c, name)? {
        Some(v) if is_up(&v) && v.phase != ContainerPhase::Asleep && is_its(&v) => {}
        _ => return Ok(()),
    }
    match c.call(Op::ContainerSignal {
        container: name.to_owned(),
        signal: "SIGKILL".into(),
    }) {
        Ok(_) => Ok(()),
        // It ended meanwhile.
        Err(f) if matches!(f.code, ErrorCode::Conflict | ErrorCode::NotFound) => Ok(()),
        Err(f) => Err(said(&format!("killing {name}"), &f)),
    }
}

/// Awake or asleep, or on its way.
pub(crate) fn is_up(v: &ContainerView) -> bool {
    !matches!(v.phase, ContainerPhase::Created | ContainerPhase::Exited)
}

/// The container of `want` gone from the engine; one that is not there is as good. Its volumes stay, and are answered by
/// name. The unnamed ones are written down in `notes` first, for the next container of the name.
pub(super) fn remove(
    socket: &Path,
    want: &Want,
    notes: &Path,
) -> Result<(Option<bool>, Vec<String>), String> {
    let mut c = connect(socket)?;
    let old = inspect(&mut c, &want.container)?;
    let ran = old
        .as_ref()
        .map(|v| v.phase != ContainerPhase::Created || v.started_ms.is_some());
    let all = all_volumes(&mut c)?;
    let known = super::kept::known(notes, want, old.as_ref(), &all)?;
    super::kept::write(notes, &want.container, &known, &[])?;
    gone(&mut c, &want.container)?;
    let mounts = old.map(|v| v.request.mounts).unwrap_or_default();
    let names: std::collections::BTreeSet<&str> = super::kept::named(&mounts)
        .chain(want.volumes.iter().map(String::as_str))
        .filter(|n| all.iter().any(|v| v.name == *n && !v.anonymous))
        .chain(super::kept::named(&known))
        .distinct();
    Ok((ran, names.into_iter().map(str::to_owned).collect()))
}

fn gone(c: &mut Client, name: &str) -> Result<(), String> {
    match c.call(Op::ContainerRemove {
        container: name.to_owned(),
        force: true,
        volumes: false,
    }) {
        Ok(_) => Ok(()),
        Err(f) if f.code == ErrorCode::NotFound => Ok(()),
        Err(f) => Err(said(&format!("removing {name}"), &f)),
    }
}

/// Where the ports of `want` were published when it was made.
fn published(v: &ContainerView, want: &Want) -> Private {
    let at = |inside: u16| {
        let mut its = v
            .request
            .ports
            .iter()
            .filter(|p| p.container_port == inside);
        its.find_map(|p| match p.host_port {
            HostPort::Fixed(port) => Some(port),
            _ => None,
        })
    };
    let beside = want.beside.iter();
    Private {
        main: want.port.and_then(at),
        beside: beside
            .filter_map(|b| Some((b.name.clone(), at(b.inside)?)))
            .keyed(),
    }
}

pub(super) use super::unseen::unseen;

/// Every volume the engine has.
pub(super) fn all_volumes(c: &mut Client) -> Result<Vec<VolumeView>, String> {
    match c.call(Op::VolumeList) {
        Ok(Answer::Volumes(all)) => Ok(all),
        Ok(_) => Err("the engine answered volume.list with something else".into()),
        Err(f) => Err(said("listing volumes", &f)),
    }
}

/// One sample of every running container, by id, which takes the engine a quarter of a second; `None` when it has
/// none to give (its VM is asleep) or does not answer.
pub fn usage(socket: &Path) -> Option<BTreeMap<String, Sampled>> {
    let mut out = None;
    if just_silent(socket).is_some() {
        return None;
    }
    // Numbers beside a row: not worth the time that a wake gives a slow engine.
    let made = Client::greeted_within(socket, CLIENT, env!("CARGO_PKG_VERSION"), SAMPLE_WITHIN);
    let mut c = noted(socket, made).ok()?;
    // A VM that falls asleep meanwhile says nothing until it is up again.
    c.give_up_at(std::time::Instant::now() + SAMPLE_WITHIN);
    let asked = c.stats(Some(SAMPLE_MS), |_, view| {
        let one = |c: doze_containers_proto::control::ContainerStatsView| {
            let s = Sampled {
                memory_bytes: c.memory_bytes,
                cpu_usec: c.cpu_usec,
            };
            (c.id, s)
        };
        out = Some(view.containers.into_iter().map(one).keyed());
        false
    });
    asked.ok().and(out)
}

/// The id the volume `name` was made with; `None` when it has none, is not there or the engine does not answer.
pub fn volume_id(socket: &Path, name: &str) -> Option<String> {
    let all = all_volumes(&mut connect(socket).ok()?).ok()?;
    let volume = all.into_iter().find(|v| v.name == name)?;
    volume.labels.get(VOLUME_LABEL).cloned()
}

/// What the container of `want`, which is ready, runs, and on which volumes.
pub(super) fn ran(socket: &Path, want: &Want) -> Result<Ran, String> {
    let mut c = connect(socket)?;
    let is = inspect(&mut c, &want.container)?.ok_or("it is there no more")?;
    let its = |v: &VolumeView| want.volumes.contains(&v.name);
    let id = |v: VolumeView| {
        let id = v.labels.get(VOLUME_LABEL).cloned().unwrap_or_default();
        (v.name, id)
    };
    Ok(Ran {
        image: want.image.clone(),
        digest: is.image_digest.to_string(),
        run: super::first_run::run_of(&is),
        volumes: all_volumes(&mut c)?.into_iter().filter(its).map(id).keyed(),
    })
}

/// Container `name`'s id, and which data it holds: the word on each volume it mounts, and the name of each that nobody
/// named (it has another each time); its own id when it keeps its data in itself. Both change when they are made again,
/// so `known`, what this answered before, stands while the id does. It wakes nothing.
pub fn data_of(
    socket: &Path,
    name: &str,
    known: Option<(String, String)>,
) -> Result<(String, String), String> {
    let mut c = connect(socket)?;
    let Some(v) = inspect(&mut c, name)? else {
        return Err("it is not made yet".into());
    };
    if let Some(known) = known.filter(|(id, _)| *id == v.id) {
        return Ok(known);
    }
    let Answer::Volumes(all) = c
        .call(Op::VolumeList)
        .map_err(|f| said("listing volumes", &f))?
    else {
        return Err("the engine answered volume.list with something else".into());
    };
    let mut data: Vec<String> = all
        .into_iter()
        .filter(|vol| vol.used_by.contains(&v.id))
        .map(|mut vol| vol.labels.remove(VOLUME_LABEL).unwrap_or(vol.name))
        .collect();
    data.order();
    let data = if data.is_empty() {
        v.id.clone()
    } else {
        data.join("+")
    };
    Ok((v.id, data))
}

/// A port on 127.0.0.1 nothing holds now, from the engine's own ports (`doze_engine::ports::free_port`): below the
/// ephemeral range, and never one this daemon handed out already. A port from `bind(0)` is one the system hands out
/// again by itself, to the next outgoing connection, in the gap before the container engine binds it.
pub(super) fn free_port() -> Result<u16, String> {
    doze_engine::ports::free_port().map_err(|e| format!("a free port: {e}"))
}

/// The engine's refusal, with what was being done and its hint.
pub fn said(doing: &str, f: &Fault) -> String {
    match &f.hint {
        Some(h) if !h.is_empty() => format!("{doing}: {} ({h})", f.message),
        _ => format!("{doing}: {}", f.message),
    }
}

#[cfg(test)]
#[path = "silence_tests.rs"]
mod silence_tests;
