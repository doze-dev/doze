//! `volume`: the engine's volumes listed, made, removed and copied out. A volume is data: removing one says what is
//! lost and asks, and one that a container uses stays. The list wakes nothing; making, removing and copying may.

use super::Run;
use super::wait;
use crate::args::{VolumeCmd, Volumes};
use crate::out::{Done, Outcome};
use crate::place::{self, Conn, Place};
use crate::render::volumes::{Copied, Listed, Made, Removed};
use doze_containers_client::control::{Answer, Op, VmPhase, VolumeView};
use doze_containers_view::Container;
use doze_containers_view::problem::{self, Problem, codes};
use doze_containers_view::volumes as said;
use doze_order::Order;
use doze_volume_copy::folder::{self, LeftOut, TOP};
use doze_volume_copy::mounted::Mounted;
use doze_volume_copy::{Engine, Until};
use std::io;
use std::path::{Path, PathBuf};

pub(crate) fn run(x: &mut Run<'_, '_>, v: &Volumes) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let all = listed(&mut conn)?;
    match &v.command {
        None | Some(VolumeCmd::Ls) => Ok(Done::ok(Listed {
            items: all,
            containers: conn.containers()?,
        })),
        Some(VolumeCmd::Create { name }) => create(x, (conn, all), name),
        Some(VolumeCmd::Rm { names }) => remove(x, &place, (conn, all), names),
        Some(VolumeCmd::Cp {
            name,
            folder,
            force,
        }) => copy(x, &place, (conn, all), (name, folder, *force)),
    }
}

/// The volumes, by name.
fn listed(conn: &mut Conn) -> Result<Vec<VolumeView>, Problem> {
    match conn.call(Op::VolumeList)? {
        Answer::Volumes(mut all) => {
            all.order_by(|a, b| (a.anonymous, &a.name).cmp(&(b.anonymous, &b.name)));
            Ok(all)
        }
        _ => Err(problem::unexpected("volume.list")),
    }
}

/// `op`, saying the wait when the engine has to wake for it.
fn waited(x: &mut Run<'_, '_>, mut conn: Conn, op: Op) -> Result<Answer, Problem> {
    let engine = conn.status()?;
    let wakes = engine.vm != VmPhase::Awake;
    let (answer, _) = wait::said(
        x,
        wait::Wait {
            to: "for the volumes",
            wakes,
            usually: engine.wakes_in_ms,
        },
        move || conn.try_call(op),
    )?;
    answer.map_err(|f| problem::fault(&f))
}

fn create(x: &mut Run<'_, '_>, (conn, all): (Conn, Vec<VolumeView>), name: &str) -> Outcome {
    if let Some(there) = all.into_iter().find(|v| v.name == name) {
        return Ok(Done::ok(Made {
            volume: there,
            was_there: true,
        }));
    }
    let op = Op::VolumeCreate {
        name: name.to_owned(),
        labels: Default::default(),
    };
    match waited(x, conn, op)? {
        Answer::Volume(volume) => Ok(Done::ok(Made {
            volume,
            was_there: false,
        })),
        _ => Err(problem::unexpected("volume.create")),
    }
}

/// Nothing goes unless all of `names` can, and somebody said yes to that.
fn remove(
    x: &mut Run<'_, '_>,
    place: &Place,
    (mut conn, all): (Conn, Vec<VolumeView>),
    names: &[String],
) -> Outcome {
    let mut going: Vec<&VolumeView> = Vec::new();
    for name in names {
        let v = said::named(&all, name).ok_or_else(|| said::no_such(name, x.inv))?;
        if !v.used_by.is_empty() {
            return Err(said::in_use(v, &conn.containers()?, x.inv));
        }
        if !going.iter().any(|g| g.name == v.name) {
            going.push(v);
        }
    }
    let agreed = x
        .mode
        .yes
        .then_some(true)
        .or_else(|| x.confirm(&said::warning(&going), said::QUESTION));
    match agreed {
        Some(true) => {}
        Some(false) => return Err(Problem::declined("nothing removed")),
        None => return Err(said::needs_a_yes(&going, x.inv)),
    }
    let mut gone = Vec::new();
    let mut problem = None;
    for v in going {
        let op = Op::VolumeRemove {
            name: v.name.clone(),
        };
        let conn = Conn::open(x, place)?;
        match waited(x, conn, op) {
            Ok(_) => gone.push(v.clone()),
            Err(p) => {
                problem = Some(p);
                break;
            }
        }
    }
    match (gone.is_empty(), problem) {
        (true, Some(p)) => Err(p),
        (_, problem) => Ok(Done {
            problem,
            ..Done::ok(Removed(gone))
        }),
    }
}

/// The folder a copy goes to, when it is not there yet or has nothing in it.
fn free(folder: &Path) -> Result<(), Problem> {
    let why = match std::fs::read_dir(folder).map(|mut all| all.next().is_some()) {
        Ok(true) => "it has files in it, and nothing is written over",
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(_) => "it is not a folder that can be read",
        Ok(false) => return Ok(()),
    };
    Err(
        Problem::new(codes::USAGE, format!("{}: {why}", folder.display()))
            .fix("name a folder that is not there yet"),
    )
}

/// Where the copy is made, beside where it goes: a copy that is cut short never looks like a whole one.
fn beside(folder: &Path) -> io::Result<PathBuf> {
    let full = std::path::absolute(folder)?;
    let name = full.file_name().unwrap_or_default().to_string_lossy();
    let parent = full.parent().unwrap_or(&full);
    std::fs::create_dir_all(parent)?;
    Ok(parent.join(format!(".{name}.dzc-copy-{}", std::process::id())))
}

/// All of the volume `name` into `folder`, until `stop` says so; its size, and what was left out.
fn copied(
    engine: &Engine,
    (name, folder): (&str, &Path),
    stop: &dyn Fn() -> bool,
) -> io::Result<(u64, Vec<LeftOut>)> {
    let part = beside(folder)?;
    let made = || {
        std::fs::create_dir(&part)?;
        let mounted = Mounted::of(engine, name, &[(TOP, name)], stop)?;
        let from = mounted.read(TOP, stop)?;
        let left_out = folder::unpack(Until { from, stop }, &part)?;
        mounted.close()?;
        let (_, bytes) = folder::measure(&part.join(TOP))?;
        // Only an empty one can be there.
        let _ = std::fs::remove_dir(folder);
        std::fs::rename(part.join(TOP), folder)?;
        Ok((bytes, left_out))
    };
    let made = made();
    let _ = std::fs::remove_dir_all(&part);
    made
}

fn copy(
    x: &mut Run<'_, '_>,
    place: &Place,
    (mut conn, all): (Conn, Vec<VolumeView>),
    (name, folder, force): (&str, &Path, bool),
) -> Outcome {
    let v = said::named(&all, name).ok_or_else(|| said::no_such(name, x.inv))?;
    let written = |containers: &[Container]| {
        let by = said::writer(v, containers).filter(|_| !force)?;
        Some(said::being_written(v, by, x.inv))
    };
    if let Some(p) = written(&conn.containers()?) {
        return Err(p);
    }
    free(folder)?;
    let engine = Engine {
        socket: place.socket(),
        docker: place.docker_socket(),
        who: "cli",
    };
    let stop = x.io.host.interrupt();
    let (bytes, left_out) = copied(&engine, (&v.name, folder), &stop).map_err(|e| {
        if stop() {
            return Problem::new(codes::INTERRUPTED, "stopped: nothing was copied");
        }
        let why = format!("{} was not copied: {e}", v.name);
        match e.kind() {
            io::ErrorKind::PermissionDenied | io::ErrorKind::StorageFull => {
                Problem::new(codes::HOME_UNUSABLE, why)
            }
            io::ErrorKind::NotFound => Problem::new(codes::ENGINE_NO_SUCH, why),
            _ => Problem::new(codes::ENGINE_REFUSED, why),
        }
    })?;
    // One that started meanwhile may have written while it was read.
    let problem = written(&conn.containers()?);
    Ok(Done {
        problem,
        ..Done::ok(Copied {
            name: v.name.clone(),
            folder: folder.display().to_string(),
            bytes,
            left_out: left_out
                .into_iter()
                .map(|(at, why)| {
                    let at = at.strip_prefix(TOP).unwrap_or(&at);
                    (doze_os::fs::shown(at).to_string(), why)
                })
                .collect(),
        })
    })
}

#[cfg(test)]
#[path = "volumes_tests.rs"]
mod tests;
