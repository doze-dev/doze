//! A container engine for a module that asks for one (capability `CONTAINERS`, module protocol minor 4;
//! docs/port/modules/containers-and-names.md). The engine is found the first time an instance of such a module starts,
//! not when the stack does, and handed to it in every call's `Instance::containers`. The host stops the containers
//! labelled with the instance's owner when the instance stops, and removes them with its data, through the engine's
//! API and by that label only.
//!
//! The engine itself is behind [`ContainerHost`]: the daemon's implementation speaks to the built-in engine through
//! `doze-containers-client`; this crate never knows which engine it is.

use super::ModuleInstance;
use crate::stack::BoxFuture;
use doze_module_proto::msg::instance::{Address, ContainerEngine, DOCKER_API, Instance};
use std::fmt::Debug;
use std::sync::{Arc, Mutex, PoisonError};

/// The name a container reaches the host by when the instance has no `.doze` name: the built-in engine serves it as
/// the host, as Docker Desktop does.
pub const HOST_GATEWAY: &str = "host.docker.internal";

/// Where the host's container engine is, and what it is asked to do for a module's instance.
pub trait ContainerHost: Send + Sync + Debug {
    /// The engine's Docker API socket, found (and its daemon started, never its VM) the first time it is asked.
    /// `None` when there is none to give: the implementation says why in its log, and the module finds one itself.
    fn locate(&self) -> BoxFuture<'_, Option<Address>>;
    /// Stops (does not remove) every container labelled `dev.doze.owner=<owner>`; how many it stopped.
    fn stop_owned<'a>(&'a self, owner: &'a str) -> BoxFuture<'a, Result<usize, String>>;
    /// Removes every container labelled `dev.doze.owner=<owner>`, with its anonymous volumes; how many it removed.
    fn remove_owned<'a>(&'a self, owner: &'a str) -> BoxFuture<'a, Result<usize, String>>;
}

/// An instance's side of it: the host, the owner its containers carry, and the engine once it was handed.
#[derive(Debug)]
pub(super) struct Handed {
    host: Arc<dyn ContainerHost>,
    owner: String,
    engine: Mutex<Option<ContainerEngine>>,
}

impl Handed {
    fn given(&self) -> Option<ContainerEngine> {
        self.engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The owner label's value for instance `name` of module `module` in stack `stack`: unique on the machine, so two
/// stacks' instances of one name never stop each other's containers.
#[must_use]
pub fn owner(module: &str, name: &str, stack: &str) -> String {
    format!("{module}/{name}.{stack}")
}

impl ModuleInstance {
    /// Its module asked for a container engine: `host` gives one, and `stack` makes its owner label unique.
    #[must_use]
    pub fn with_containers(mut self, host: Arc<dyn ContainerHost>, stack: &str) -> Self {
        self.containers = Some(Handed {
            host,
            owner: owner(&self.base.engine, &self.base.name, stack),
            engine: Mutex::new(None),
        });
        self
    }

    /// The value of `dev.doze.owner` on its containers, if its module runs any.
    pub fn containers_owner(&self) -> Option<&str> {
        self.containers.as_ref().map(|h| h.owner.as_str())
    }

    /// The engine handed to it so far, filled into `i` (every call's instance carries it once it was found).
    pub(super) fn fill_containers(&self, i: &mut Instance) {
        i.containers = self.containers.as_ref().and_then(Handed::given);
    }

    /// Finds the engine the first time a start needs it (again at a later start if there was none) and fills it in.
    pub(super) async fn hand_containers(&self, i: &mut Instance) {
        let Some(h) = &self.containers else {
            return;
        };
        if h.given().is_none() {
            let Some(socket) = h.host.locate().await else {
                return;
            };
            let host_name = if self.base.host.is_empty() {
                HOST_GATEWAY.to_owned()
            } else {
                self.base.host.clone()
            };
            *h.engine.lock().unwrap_or_else(PoisonError::into_inner) = Some(ContainerEngine {
                socket,
                api: DOCKER_API.into(),
                host_name,
                owner: h.owner.clone(),
            });
        }
        self.fill_containers(i);
    }

    /// The instance stopped: its containers on the engine it was handed are stopped, not removed. Nothing is asked of
    /// an engine this daemon never handed it (it ran none there).
    pub async fn stop_containers(&self) -> Result<usize, String> {
        match &self.containers {
            Some(h) if h.given().is_some() => h.host.stop_owned(&h.owner).await,
            _ => Ok(0),
        }
    }

    /// Its data is being removed: so are its containers, handed this run or an earlier one.
    pub async fn remove_containers(&self) -> Result<usize, String> {
        match &self.containers {
            Some(h) => h.host.remove_owned(&h.owner).await,
            None => Ok(0),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use doze_module_host::{Downloads, Pool, Services};
    use doze_module_proto::msg::error::{Error, ErrorKind};
    use doze_module_proto::msg::run::{Ensure, Ensured};
    use doze_module_proto::msg::value::{Node, Value};

    struct NoDownloads;

    impl Downloads for NoDownloads {
        fn resolve_major<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
        ) -> doze_module_host::BoxFuture<'a, Result<String, Error>> {
            Box::pin(async { Err(Error::new(ErrorKind::Unsupported, "none")) })
        }
        fn ensure<'a>(
            &'a self,
            _: &'a Ensure,
        ) -> doze_module_host::BoxFuture<'a, Result<Ensured, Error>> {
            Box::pin(async { Err(Error::new(ErrorKind::Unsupported, "none")) })
        }
    }

    /// An engine that is there once `up`, and says what it was asked.
    #[derive(Debug, Default)]
    struct Fake {
        up: Mutex<bool>,
        asked: Mutex<Vec<String>>,
    }

    impl Fake {
        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl ContainerHost for Fake {
        fn locate(&self) -> BoxFuture<'_, Option<Address>> {
            self.asked.lock().unwrap().push("locate".into());
            let up = *self.up.lock().unwrap();
            Box::pin(async move { up.then(|| Address::Unix("/run/docker.sock".into())) })
        }
        fn stop_owned<'a>(&'a self, owner: &'a str) -> BoxFuture<'a, Result<usize, String>> {
            self.asked.lock().unwrap().push(format!("stop {owner}"));
            Box::pin(async { Ok(1) })
        }
        fn remove_owned<'a>(&'a self, owner: &'a str) -> BoxFuture<'a, Result<usize, String>> {
            self.asked.lock().unwrap().push(format!("remove {owner}"));
            Box::pin(async { Ok(1) })
        }
    }

    fn instance(host: &str) -> ModuleInstance {
        let services = Services {
            downloads: Arc::new(NoDownloads),
            backends: None,
            notices: None,
        };
        let pool = Arc::new(Pool::new(
            services,
            Arc::new(|_| None),
            std::time::Duration::from_secs(60),
        ));
        let base = Instance {
            name: "aws".into(),
            engine: "aws".into(),
            version: String::new(),
            data_dir: String::new(),
            socket_dir: String::new(),
            spec: Node::bare(Value::Map(Default::default())),
            host: host.into(),
            listeners: Default::default(),
            deps: vec![],
            toolchain: None,
            dir: String::new(),
            containers: None,
        };
        ModuleInstance::new(pool, base, vec![], "x", false)
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_engine_is_found_at_the_first_start_that_finds_one_and_carried_by_every_call() {
        let fake = Arc::new(Fake::default());
        let mi = instance("aws.shop.doze").with_containers(fake.clone(), "shop");
        assert_eq!(mi.containers_owner(), Some("aws/aws.shop"));
        let mut i = mi.base.clone();
        // No engine yet: nothing handed, and nothing to stop.
        mi.hand_containers(&mut i).await;
        assert_eq!(i.containers, None);
        assert_eq!(mi.stop_containers().await, Ok(0));
        *fake.up.lock().unwrap() = true;
        mi.hand_containers(&mut i).await;
        let want = ContainerEngine {
            socket: Address::Unix("/run/docker.sock".into()),
            api: "docker".into(),
            host_name: "aws.shop.doze".into(),
            owner: "aws/aws.shop".into(),
        };
        assert_eq!(i.containers.as_ref(), Some(&want));
        // Found once: a later start and every other call's instance carry it without asking again.
        let mut later = mi.base.clone();
        mi.hand_containers(&mut later).await;
        let mut other = mi.base.clone();
        mi.fill_containers(&mut other);
        assert_eq!(
            (later.containers, other.containers),
            (Some(want.clone()), Some(want))
        );
        assert_eq!(fake.asked(), ["locate", "locate"]);
        assert_eq!(mi.stop_containers().await, Ok(1));
        assert_eq!(mi.remove_containers().await, Ok(1));
        assert_eq!(
            fake.asked()[2..],
            ["stop aws/aws.shop", "remove aws/aws.shop"]
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_module_that_did_not_ask_is_given_nothing_and_its_engine_never_asked() {
        let mi = instance("db.shop.doze");
        let mut i = mi.base.clone();
        mi.hand_containers(&mut i).await;
        assert_eq!(i.containers, None);
        assert_eq!(mi.containers_owner(), None);
        assert_eq!(
            (mi.stop_containers().await, mi.remove_containers().await),
            (Ok(0), Ok(0))
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn without_names_a_container_reaches_the_host_by_the_gateway_name() {
        let fake = Arc::new(Fake::default());
        *fake.up.lock().unwrap() = true;
        let mi = instance("").with_containers(fake.clone(), "shop");
        let mut i = mi.base.clone();
        mi.hand_containers(&mut i).await;
        assert_eq!(i.containers.unwrap().host_name, HOST_GATEWAY);
        // Its data removed in a later run, before any start: removed all the same.
        let fresh = instance("").with_containers(fake.clone(), "shop");
        assert_eq!(fresh.remove_containers().await, Ok(1));
        assert_eq!(
            fake.asked().last().map(String::as_str),
            Some("remove aws/aws.shop")
        );
    }
}
