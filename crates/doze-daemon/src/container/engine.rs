//! The engine's side of a container block, as blocking calls over its control protocol: where it answers, and
//! [`ensure`], which makes a container ready to start (image, volumes, the container) without starting it.

use super::first_start::{FirstStart, VOLUME_LABEL, new_id};
use super::request::{BLOCK_LABEL, SPEC_LABEL, STACK_LABEL, Want};
use super::usage::Sampled;
use doze_containers_client::{Client, ConnectError};
use doze_containers_proto::control::{
    Answer, ContainerPhase, ContainerView, Create, Event, EventKind, Op, PullProgress, Sleep,
    VolumeView,
};
use doze_containers_proto::{ErrorCode, Fault};
use doze_runspec::HostPort;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The name this daemon gives itself in the engine's hello (the engine's log and `who` say it).
pub const CLIENT: &str = "doze stack";

/// The least the engine takes for a sample.
const SAMPLE_MS: u32 = 250;
/// How long a sample is waited for.
const SAMPLE_WITHIN: std::time::Duration = std::time::Duration::from_secs(2);

/// What a ready container is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub id: String,
    /// The port on 127.0.0.1 its port is published on, where doze's front door sends connections.
    pub private_port: Option<u16>,
}

/// The engine's control socket under doze's home (the engine's own rule: `doze-containers-client::dirs`).
pub fn socket(home: &Path) -> PathBuf {
    let dirs = doze_containers_client::dirs::Dirs::under(home, &std::env::temp_dir());
    doze_containers_client::socket(&dirs.run)
}

/// Connects, saying who asks.
pub fn connect(socket: &Path) -> Result<Client, String> {
    connected(Client::connect_as(
        socket,
        CLIENT,
        env!("CARGO_PKG_VERSION"),
    ))
}

/// The same, but a call the engine says nothing to for `limit` fails.
pub fn connect_within(socket: &Path, limit: std::time::Duration) -> Result<Client, String> {
    let version = env!("CARGO_PKG_VERSION");
    connected(Client::connect_within(socket, CLIENT, version, limit))
}

fn connected(made: Result<Client, ConnectError>) -> Result<Client, String> {
    made.map_err(|e| match e {
        ConnectError::NoEngine { socket, why } => format!(
            "the containers engine does not answer at {} ({why}): start it with `doze containers engine start`",
            socket.display()
        ),
        e => format!("the containers engine: {e}"),
    })
}

/// The container `want` describes, ready to start: the one there if it was made from the same block, else made
/// again (its volumes are kept). The image is pulled only when it is missing. `first` notes what a volume made here is
/// first filled with, and `made` holds the volumes made here.
pub fn ensure(
    socket: &Path,
    want: &Want,
    first: &FirstStart,
    made: &Mutex<BTreeSet<String>>,
) -> Result<Prepared, String> {
    let mut c = connect(socket)?;
    if let Some(v) = inspect(&mut c, &want.container)? {
        if v.request.labels.get(SPEC_LABEL) == Some(&want.fingerprint()) {
            return Ok(Prepared {
                private_port: published(&v),
                id: v.id,
            });
        }
        let _ = c.call(Op::ContainerStop {
            container: v.id.clone(),
            grace_secs: Some(super::STOP_GRACE_SECS),
        });
        c.call(Op::ContainerRemove {
            container: v.id,
            force: true,
            volumes: false,
        })
        .map_err(|f| said("removing the container made from an older block", &f))?;
    }
    if !has_image(&mut c, &want.image)? {
        pull(&mut c, &want.image)?;
    }
    first.begin(want, &volumes(&mut c, want, made)?)?;
    let private = match want.port {
        Some(_) => Some(free_port()?),
        None => None,
    };
    let made = c
        .call(Op::ContainerCreate(Box::new(Create {
            name: Some(want.container.clone()),
            image: want.image.clone(),
            request: want.request(private),
            // doze's daemon decides when it sleeps (`container.sleep`); the engine never does on its own.
            sleep: Sleep::Never,
            stack: Some(want.stack.clone()),
            auto_remove: false,
        })))
        .map_err(|f| said("creating it", &f))?;
    let Answer::Container(v) = made else {
        return Err("the engine answered container.create with something else".into());
    };
    Ok(Prepared {
        id: v.id,
        private_port: private,
    })
}

/// The container named `name`, if there is one.
pub fn inspect(c: &mut Client, name: &str) -> Result<Option<ContainerView>, String> {
    match c.call(Op::ContainerInspect {
        container: name.to_owned(),
    }) {
        Ok(Answer::Container(v)) => Ok(Some(*v)),
        Ok(_) => Err("the engine answered container.inspect with something else".into()),
        Err(f) if f.code == ErrorCode::NotFound => Ok(None),
        Err(f) => Err(said("looking for it", &f)),
    }
}

/// Whether the engine says that it has no container with this `id`. One that does not answer says nothing of it.
pub(super) fn is_gone(socket: &Path, id: &str) -> bool {
    let there = connect(socket).and_then(|mut c| inspect(&mut c, id));
    matches!(there, Ok(None))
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
    let mut c = connect(socket)?;
    match inspect(&mut c, name)? {
        Some(v) if !matches!(v.phase, ContainerPhase::Created | ContainerPhase::Exited) => {}
        _ => return Ok(()),
    }
    match c.call(Op::ContainerStop {
        container: name.to_owned(),
        grace_secs: Some(super::STOP_GRACE_SECS),
    }) {
        Ok(_) => Ok(()),
        Err(f) if matches!(f.code, ErrorCode::Unchanged | ErrorCode::NotFound) => Ok(()),
        Err(f) => Err(said(&format!("stopping {name}"), &f)),
    }
}

/// Container `name` gone from the engine, and its volumes left; one that is not there is as good.
pub fn remove(socket: &Path, name: &str) -> Result<(), String> {
    let mut c = connect(socket)?;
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

/// The host port its published port is on, as it was made.
fn published(v: &ContainerView) -> Option<u16> {
    v.request.ports.iter().find_map(|p| match p.host_port {
        HostPort::Fixed(port) => Some(port),
        _ => None,
    })
}

/// Whether the engine has `image`, compared as Docker does (`alpine` is `docker.io/library/alpine:latest`).
fn has_image(c: &mut Client, image: &str) -> Result<bool, String> {
    let want: Option<doze_oci::Reference> = image.parse().ok();
    let Answer::Images(all) = c
        .call(Op::ImageList)
        .map_err(|f| said("listing images", &f))?
    else {
        return Err("the engine answered image.list with something else".into());
    };
    Ok(all
        .iter()
        .flat_map(|i| &i.references)
        .any(|r| r == image || (want.is_some() && r.parse::<doze_oci::Reference>().ok() == want)))
}

fn pull(c: &mut Client, image: &str) -> Result<(), String> {
    let mut ready = false;
    c.stream(
        Op::ImagePull {
            reference: image.to_owned(),
            platform: None,
        },
        |e: Event| {
            if let EventKind::Pull(PullProgress::Ready(_)) = e.kind {
                ready = true;
            }
            true
        },
    )
    .map_err(|f| said(&format!("pulling {image}"), &f))?;
    if ready {
        Ok(())
    } else {
        Err(format!("pulling {image} ended without the image"))
    }
}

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
    let mut c = connect(socket).ok()?;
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
        out = Some(view.containers.into_iter().map(one).collect());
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

/// Its volumes, made when missing, labelled with the stack and the block, which say that they are this block's to delete
/// (`reset.rs`), and with an id. Those made now, with their ids. Each is in `made` from before the engine has it, so that
/// one who looks meanwhile knows it to be new.
fn volumes(
    c: &mut Client,
    want: &Want,
    made: &Mutex<BTreeSet<String>>,
) -> Result<BTreeMap<String, String>, String> {
    let mut ids = BTreeMap::new();
    if want.volumes.is_empty() {
        return Ok(ids);
    }
    let have = all_volumes(c)?;
    for name in &want.volumes {
        if have.iter().any(|v| &v.name == name) {
            continue;
        }
        let id = new_id()?;
        let labels = BTreeMap::from([
            (STACK_LABEL.to_owned(), want.stack.clone()),
            (BLOCK_LABEL.to_owned(), want.block.clone()),
            (VOLUME_LABEL.to_owned(), id.clone()),
        ]);
        crate::lock(made).insert(name.clone());
        let Err(f) = c.call(Op::VolumeCreate {
            name: name.clone(),
            labels,
        }) else {
            ids.insert(name.clone(), id);
            continue;
        };
        crate::lock(made).remove(name);
        if f.code != ErrorCode::Conflict {
            return Err(said(&format!("creating volume {name}"), &f));
        }
    }
    Ok(ids)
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
    data.sort();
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
fn free_port() -> Result<u16, String> {
    doze_engine::ports::free_port().map_err(|e| format!("a free port: {e}"))
}

/// The engine's refusal, with what was being done and its hint.
pub fn said(doing: &str, f: &Fault) -> String {
    match &f.hint {
        Some(h) if !h.is_empty() => format!("{doing}: {} ({h})", f.message),
        _ => format!("{doing}: {}", f.message),
    }
}
