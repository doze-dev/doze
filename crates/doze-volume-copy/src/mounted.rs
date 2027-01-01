//! A container's volumes, open to be copied while the container itself is stopped. The engine (0.1.11) hands out no
//! volume and shows one only in a container that runs, so one of doze's own mounts them: no network, no name of the
//! project's on it, and gone by itself when the one who asked is (`program.rs`).

use crate::program;
use crate::walk::Whole;
use crate::{Engine, STOPPED, Stop};
use doze_containers_client::control::{Answer, ContainerPhase, Create, Op, Sleep};
use doze_containers_client::docker::{Docker, Ending, Ends};
use doze_containers_client::{Client, ErrorCode, Fault, LocalStream};

use doze_runspec::{ContainerRequest, Mount, NetworkMode};
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::time::{Duration, Instant};

/// The folder the volumes are under.
const UNDER: &str = "/v";
/// How long the engine may say nothing to what is asked of it.
const ANSWERS_WITHIN: Duration = Duration::from_secs(300);
/// How long the helper has to write its last to the disk.
const LETS_GO_WITHIN: Duration = Duration::from_secs(30);
/// How long it is waited for until the helper is gone, once nothing is wanted of it.
const GOES_WITHIN: Duration = Duration::from_secs(5);

/// The helper, with its volumes mounted.
#[derive(Debug)]
pub struct Mounted {
    client: Client,
    docker: Docker,
    name: String,
    image: String,
    /// Its input: it ends with this.
    input: Option<LocalStream>,
    written: bool,
}

fn said(doing: &str) -> impl Fn(Fault) -> io::Error {
    move |f| io::Error::other(format!("{doing}: {}", f.message))
}

/// The engine, for this.
pub fn connect(engine: &Engine) -> io::Result<Client> {
    let version = env!("CARGO_PKG_VERSION");
    Client::connect_within(&engine.socket, engine.who, version, ANSWERS_WITHIN)
        .map_err(|e| io::Error::other(format!("the containers engine: {e}")))
}

fn until(stop: Stop<'_>) -> Ends<'_> {
    Ends {
        asked: stop,
        says: STOPPED,
    }
}

/// Answers whether it was there.
fn unless_gone(c: &mut Client, op: Op, doing: &str) -> io::Result<bool> {
    match c.call(op) {
        Ok(_) => Ok(true),
        Err(f) if f.code == ErrorCode::NotFound => Ok(false),
        Err(f) => Err(said(doing)(f)),
    }
}

/// The name of the helper that has the volumes of `container` open. One name for each container: whatever a killed doze left
/// is found, and goes.
#[must_use]
pub fn helper(container: &str) -> String {
    format!("doze-copies-{container}")
}

/// Says of a helper that it only looks: nobody asked for it, and it lets go by itself in a moment.
pub const LOOKS: &str = "dev.doze.looks";

fn removed(name: &str) -> Op {
    Op::ContainerRemove {
        container: name.to_owned(),
        force: true,
        volumes: false,
    }
}

impl Mounted {
    /// The volumes `volumes` of `container`: each by its name in the block, and the engine's.
    pub fn of(
        engine: &Engine,
        container: &str,
        volumes: &[(&str, &str)],
        stop: Stop<'_>,
    ) -> io::Result<Mounted> {
        Mounted::saying(engine, container, volumes, BTreeMap::new(), stop)
    }

    /// [`Mounted::of`] for a look that nobody asked for ([`LOOKS`]).
    pub(crate) fn to_look(
        engine: &Engine,
        container: &str,
        volumes: &[(&str, &str)],
        stop: Stop<'_>,
    ) -> io::Result<Mounted> {
        let looks = BTreeMap::from([(LOOKS.to_owned(), "true".to_owned())]);
        Mounted::saying(engine, container, volumes, looks, stop)
    }

    fn saying(
        engine: &Engine,
        container: &str,
        volumes: &[(&str, &str)],
        labels: BTreeMap<String, String>,
        stop: Stop<'_>,
    ) -> io::Result<Mounted> {
        let docker = Docker::at(engine.docker.clone());
        let mut client = connect(engine)?;
        let name = helper(container);
        unless_gone(&mut client, removed(&name), "removing an old helper")?;
        let image = program::name_for(container);
        docker.send(
            ("POST", "/images/load?quiet=true"),
            "application/x-tar",
            &mut program::image(&image)?.as_slice(),
            until(stop),
        )?;
        let mount = |(its, named): &(&str, &str)| Mount::Volume {
            name: Some((*named).to_owned()),
            target: format!("{UNDER}/{its}"),
            read_only: false,
            nocopy: true,
            subpath: None,
        };
        let request = ContainerRequest {
            mounts: volumes.iter().map(mount).collect(),
            network_mode: NetworkMode::None,
            open_stdin: true,
            labels,
            ..ContainerRequest::default()
        };
        let create = Op::ContainerCreate(Box::new(Create {
            name: Some(name.clone()),
            image: image.clone(),
            request,
            sleep: Sleep::Never,
            stack: None,
            auto_remove: true,
        }));
        client.call(create).map_err(said("mounting its volumes"))?;
        let mut held = Mounted {
            client,
            docker,
            name,
            image,
            input: None,
            written: false,
        };
        held.begin()?;
        Ok(held)
    }

    /// Attached before it starts, so that there is no moment in which it would outlive its asker.
    fn begin(&mut self) -> io::Result<()> {
        let attach = Op::ContainerAttach {
            container: self.name.clone(),
        };
        let answer = self
            .client
            .call(attach)
            .map_err(said("holding the helper"))?;
        let Answer::Stream(ticket) = answer else {
            return Err(io::Error::other(
                "the engine answered container.attach with something else",
            ));
        };
        self.input = Some(self.client.open(&ticket)?);
        let start = Op::ContainerStart {
            container: self.name.clone(),
        };
        self.client
            .call(start)
            .map(drop)
            .map_err(said("starting the helper that opens its volumes"))
    }

    /// All of the volume `its` as a tar, whose entries are under `its/`: one that ends before its end is an error.
    pub fn read<'a>(&self, its: &str, stop: Stop<'a>) -> io::Result<impl Read + use<'a>> {
        let path = format!("/containers/{}/archive?path={UNDER}/{its}", self.name);
        self.docker.get(&path, until(stop)).map(Whole::of)
    }

    /// Such a tar put into the volumes. What is in them stays, but for what it names.
    pub fn write(&mut self, tar: &mut dyn Read, stop: Stop<'_>) -> io::Result<()> {
        self.written = true;
        let path = format!("/containers/{}/archive?path={UNDER}", self.name);
        let to = ("PUT", path.as_str());
        self.docker.send(to, "application/x-tar", tar, until(stop))
    }

    /// Lets the volumes go, once what was written is on the disk: the helper sees to that before it ends by itself, and one
    /// that ended in any other way may not have. After a copy out of them there is nothing to see to.
    pub fn close(mut self) -> io::Result<()> {
        let ending = match self.written {
            true => Some(self.docker.ending(&self.name, LETS_GO_WITHIN)?),
            false => None,
        };
        self.input = None;
        if let Some(code) = ending.map(Ending::code).transpose()?.filter(|c| *c != 0) {
            return Err(io::Error::other(format!(
                "what held the volumes open was ended ({code}) before all was on the disk"
            )));
        }
        let from = Instant::now();
        loop {
            let look = Op::ContainerInspect {
                container: self.name.clone(),
            };
            if !unless_gone(&mut self.client, look, "waiting for the helper")? {
                return Ok(());
            }
            if from.elapsed() > LETS_GO_WITHIN {
                return Err(io::Error::other(
                    "the containers engine did not write the last of it to the disk",
                ));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        self.input = None;
        // An engine that hangs is not waited for: the helper goes by itself, and the next one looks for it.
        self.client.give_up_at(Instant::now() + GOES_WITHIN);
        let _ = self.client.call(removed(&self.name));
        let image = std::mem::take(&mut self.image);
        let _ = self.client.call(Op::ImageRemove { image });
    }
}

/// Which run of a container it is, to see whether there was another since. `None`: there is no such container.
pub type Run = Option<(String, Option<u64>)>;

/// The last run of `container`, which is over.
pub fn asleep(engine: &Engine, container: &str) -> io::Result<Run> {
    let look = Op::ContainerInspect {
        container: container.to_owned(),
    };
    let is = match connect(engine)?.call(look) {
        Ok(Answer::Container(v)) => v,
        Err(f) if f.code == ErrorCode::NotFound => return Ok(None),
        Err(f) => return Err(said(&format!("looking at {container}"))(f)),
        Ok(_) => {
            return Err(io::Error::other(
                "the engine answered container.inspect with something else",
            ));
        }
    };
    use ContainerPhase::{Dozing, Running, Waking};
    if matches!(is.phase, Running | Waking | Dozing) {
        return Err(io::Error::other(format!(
            "somebody started the container {container} meanwhile, so its data may be half written"
        )));
    }
    Ok(Some((is.id, is.started_ms)))
}

/// The volume `name` of `container` there and empty, saying `labels`, whatever was in it; no container but a helper that a
/// killed doze left may mount it. `labels`: `None`: it is not made again.
pub fn emptied(
    engine: &Engine,
    (container, name): (&str, &str),
    labels: Option<&BTreeMap<String, String>>,
) -> io::Result<()> {
    let mut c = connect(engine)?;
    let from = Instant::now();
    loop {
        let remove = Op::VolumeRemove {
            name: name.to_owned(),
        };
        let gone = unless_gone(
            &mut c,
            removed(&helper(container)),
            "removing an old helper",
        )
        .and_then(|_| unless_gone(&mut c, remove, &format!("removing the volume {name}")));
        match gone {
            Ok(_) => break,
            // The helper ends by itself too, and has the volume until it has.
            Err(_) if from.elapsed() < LETS_GO_WITHIN => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e),
        }
    }
    let Some(labels) = labels else {
        return Ok(());
    };
    let create = Op::VolumeCreate {
        name: name.to_owned(),
        labels: labels.clone(),
    };
    c.call(create)
        .map(drop)
        .map_err(said(&format!("making the volume {name}")))
}
