//! What a shared container is made of: doze's recipe for its image (`doze-config`, `recipes.rs`), run by the containers
//! engine.

use super::{Parts, SharedPlanner, Sharing, inside};
use crate::container::ContainerPlanner;
use doze_config::recipes::Recipes;
use doze_config::shared_image::SharedImage;
use doze_config::{Config, Instance};
use doze_engine::stack::Planner;
use std::path::PathBuf;
use std::sync::Arc;

/// A container ready to be added to the daemon.
pub(crate) struct Made {
    pub planner: Arc<dyn Planner>,
    /// It, when it is one of the containers engine's: what the daemon follows.
    pub container: Option<Arc<ContainerPlanner>>,
    pub sharing: Sharing,
}

/// What containers are made of; the tests have one that runs processes.
pub(crate) trait Maker: Send + Sync + std::fmt::Debug {
    /// Whether there is a recipe for `image`; an error says what there is.
    fn has(&self, image: &SharedImage) -> Result<(), String>;

    /// `image`'s container under the name `key`, as doze.hcl would have it.
    fn instance(&self, key: &str, image: &SharedImage) -> Result<Instance, String>;

    /// How `i` is run, and what `parts` is told of it.
    fn made(&self, i: &Instance, parts: &Parts) -> Result<Made, String>;
}

/// The one of the daemon.
#[derive(Debug)]
pub(crate) struct FromRecipes {
    pub recipes: &'static Recipes,
    pub cfg: Config,
    /// This program, which runs a container's process.
    pub program: PathBuf,
}

impl Maker for FromRecipes {
    fn has(&self, image: &SharedImage) -> Result<(), String> {
        self.recipes.has(image)
    }

    fn instance(&self, key: &str, image: &SharedImage) -> Result<Instance, String> {
        self.recipes.container(key, image)
    }

    fn made(&self, i: &Instance, parts: &Parts) -> Result<Made, String> {
        let p = ContainerPlanner::new(&self.cfg, i, self.program.clone());
        let p = Arc::new(p.ok_or_else(|| format!("{} is no container", i.name))?);
        let want = p.want();
        let shown = i.shown.clone();
        let sharing = Sharing {
            container: i.name.clone(),
            image: want.image.clone(),
            per_stack: i.container().and_then(|c| c.per_stack.clone()),
            url: i.url.clone(),
            inside: Arc::new(inside::InEngine::new(
                p.socket().to_owned(),
                want.container.clone(),
            )),
            shown: doze_engine::stack::Shown::by(move |text| shown.owned(text)),
        };
        Ok(Made {
            planner: Arc::new(SharedPlanner::new(p.clone(), parts.clone())),
            container: Some(p),
            sharing,
        })
    }
}
