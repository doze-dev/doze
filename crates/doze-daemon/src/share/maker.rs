//! How a shared container is run: by the containers engine, as any `container` block's.

use super::shares::Data;
use super::{SharedPlanner, Shares};
use crate::container::ContainerPlanner;
use doze_config::{Config, Instance};
use doze_engine::stack::Planner;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// A container ready to be added to the daemon.
pub(crate) struct Made {
    pub planner: Arc<dyn Planner>,
    /// It, when it is one of the containers engine's: what the daemon follows.
    pub container: Option<Arc<ContainerPlanner>>,
    pub data: Arc<dyn Data>,
}

/// What runs them; the tests have one that runs processes.
pub(crate) trait Maker: Send + Sync + std::fmt::Debug {
    /// How `i` is run. Nothing is made or started yet.
    fn made(&self, i: &Instance, shares: &Shares) -> Result<Made, String>;
}

/// The one of the daemon.
#[derive(Debug)]
pub(crate) struct InEngine {
    pub cfg: Config,
    /// This program, which runs a container's process.
    pub program: PathBuf,
}

impl Maker for InEngine {
    fn made(&self, i: &Instance, shares: &Shares) -> Result<Made, String> {
        let p = ContainerPlanner::new(&self.cfg, i, self.program.clone());
        let p = Arc::new(p.ok_or_else(|| format!("{} is no container", i.name))?);
        let data = Volumes {
            socket: p.socket().to_owned(),
            container: p.want().container.clone(),
            known: Mutex::default(),
        };
        Ok(Made {
            planner: Arc::new(SharedPlanner::new(p.clone(), shares.clone())),
            container: Some(p),
            data: Arc::new(data),
        })
    }
}

/// The container `i` as [`InEngine`] has it, for one who only looks while no daemon runs: under the doze home `home`.
pub(super) fn there(home: &std::path::Path, i: &Instance) -> Option<ContainerPlanner> {
    let env = [("DOZE_HOME".to_owned(), home.to_string_lossy().into_owned())];
    let path = doze_projects::shared::config(home);
    let stack = format!("stack = {:?}\n", doze_projects::shared::NAME);
    let cfg = crate::entry::with_options("", &doze_config::NoModules, env.into(), |o| {
        doze_config::parse(&stack, &path.to_string_lossy(), o, false)
    });
    ContainerPlanner::new(&cfg.ok()?, i, PathBuf::new())
}

/// The data of a container in the engine: that of its volumes, or its own when it has none.
#[derive(Debug)]
struct Volumes {
    socket: PathBuf,
    /// Its name there.
    container: String,
    /// The container's id and its data: a container mounts what it was made with, for as long as it is there.
    known: Mutex<Option<(String, String)>>,
}

impl Data for Volumes {
    fn data(&self) -> Result<String, String> {
        let mut known = crate::lock(&self.known);
        let now = crate::container::engine::data_of(&self.socket, &self.container, known.take())?;
        *known = Some(now.clone());
        Ok(now.1)
    }
}
