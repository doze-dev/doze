//! Where the pages get their view-models: a live broker, or (in tests) the "larder" fixtures.
//!
//! Handlers ask the source for a model and render it; they never know which kind it is.

use crate::backend::Backend;
use crate::facts::{self, Facts};
use crate::format::date_time;
use crate::gather;
use crate::model::Chrome;
use crate::model::{Access, ConnectView, HomeView, ProbeView};
use crate::probe::Prober;
use crate::snippets;

mod consumers;
mod data;
mod groups;
mod live;
mod settings;
mod story;
mod topics;

pub use data::ErasedAll;

/// A live broker: the in-process handle, how it was started, and the advertised-listener check.
#[derive(Debug)]
pub struct Live {
    pub backend: Backend,
    pub facts: Facts,
    pub prober: Prober,
    /// What the broker was asked, if the console was started with a recorder.
    pub recorder: Option<std::sync::Arc<crate::recorder::Recorder>>,
    /// The flags and the rest of how the binary started the broker (empty where not known).
    pub start: crate::facts_start::StartFacts,
    /// The Lab, when it is on (`--lab`, the default): the broker's fault table and the rehearsals kept. None: switched off.
    pub lab: Option<std::sync::Arc<crate::lab::Lab>>,
    /// The door that closes to other machines while the broker has ACLs; None: nothing to close (a loopback console,
    /// or `--console-unprotected`).
    pub door: Option<crate::door::Door>,
    /// The schema registry beside the broker, or why there is none.
    pub schemas: crate::schemas::Schemas,
    /// The looks at the data directory a page asked for: each topic's growth, and the last heads-up (nothing samples on a
    /// timer).
    pub growth: crate::growth::Growth,
}

impl Live {
    #[must_use]
    pub fn new(backend: Backend, facts: Facts) -> Self {
        let prober = Prober::new(facts.clone(), backend.clone());
        Self {
            backend,
            facts,
            prober,
            recorder: None,
            start: crate::facts_start::StartFacts::default(),
            lab: None,
            door: None,
            schemas: crate::schemas::Schemas::default(),
            growth: crate::growth::Growth::default(),
        }
    }

    /// The same, closing to other machines while the broker has ACLs (a console beyond loopback that only an open broker let
    /// start without `--console-unprotected`).
    #[must_use]
    pub fn with_door(mut self, door: crate::door::Door) -> Self {
        self.door = Some(door);
        self
    }

    /// The same, with the Lab on over the fault table the server was given.
    #[must_use]
    pub fn with_lab(mut self, table: std::sync::Arc<kafka_server::fault::FaultTable>) -> Self {
        self.lab = Some(std::sync::Arc::new(crate::lab::Lab::new(table)));
        self
    }

    /// The same, with the schema registry (or why there is none).
    #[must_use]
    pub fn with_schemas(mut self, schemas: crate::schemas::Schemas) -> Self {
        self.schemas = schemas;
        self
    }

    /// The same, told how the binary started the broker: the Settings and Access pages say it.
    #[must_use]
    pub fn with_start(mut self, start: crate::facts_start::StartFacts) -> Self {
        self.start = start;
        self
    }

    fn access(&self) -> Access {
        let (acls, allow) = self
            .backend
            .instance()
            .map_or((0, true), |i| (i.acls, i.acl_default_allow));
        facts::access(&self.facts, acls, allow)
    }

    /// Home. A read of Home never dials: it shows what the last advertised-listener check said, however old, or "Not
    /// checked" before the first. Home can be refreshed on an interval, and a dial of an unreachable address can hold a read
    /// for up to 1.5 s; only "Check again" (`POST /api/v1/probe`) dials.
    async fn home(&self) -> HomeView {
        let now = now_ms();
        let (topics, partitions) = gather::counts(&self.backend).await;
        let looked = gather::nearest(&self.backend, now).await;
        let access = self.access();
        let instance = self
            .backend
            .instance()
            .map(|i| gather::instance_view(&i, &self.facts, access, now));
        let probe = self.prober.peek();
        let instance = instance.unwrap_or_else(|| unknown_instance(&self.facts, &probe));
        HomeView {
            state: gather::choose(topics, looked.attention),
            listen: self.facts.bootstrap(),
            loopback: self.facts.loopback(),
            topics,
            partitions,
            probe,
            instance,
            unchecked: looked.unchecked,
            spoke: self.recorder.as_ref().map(|r| r.spoke()),
            disk: gather::data::alarm(&self.backend, &self.growth).await,
            offline: self
                .backend
                .offline_partitions()
                .into_iter()
                .map(|(topic, partition, cause)| crate::model::OfflinePartition {
                    topic,
                    partition,
                    cause,
                })
                .collect(),
        }
    }
}

/// The milliseconds since the epoch now.
#[must_use]
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The instance card for a caller the broker will not describe the cluster to: only what the flags say.
fn unknown_instance(facts: &Facts, _probe: &ProbeView) -> crate::model::InstanceView {
    crate::model::InstanceView {
        started: date_time(now_ms()),
        up_secs: 0,
        last_stop: crate::model::StopView::None,
        open_partitions: 0,
        max_open_partitions: 0,
        open_files: None,
        resident_bytes: None,
        threads: None,
        profile: format!("Kafka {}", facts.kafka_major),
        access: facts::access(facts, 0, true),
        data_dir: String::new(),
    }
}

/// The data of the pages.
#[derive(Debug)]
pub enum Source {
    Live(Box<Live>),
    #[cfg(any(test, feature = "examples"))]
    Fixture,
}

impl Source {
    /// The schema registry, or why there is none (the fixtures have none).
    #[must_use]
    pub fn schemas(&self) -> &crate::schemas::Schemas {
        match self {
            Self::Live(l) => &l.schemas,
            #[cfg(any(test, feature = "examples"))]
            Self::Fixture => {
                static NONE: crate::schemas::Schemas =
                    crate::schemas::Schemas::Off(crate::schemas::Off::Absent);
                &NONE
            }
        }
    }

    /// The top bar.
    pub async fn chrome(&self) -> Chrome {
        match self {
            Self::Live(l) => facts::chrome(&l.facts, &l.access()),
            #[cfg(any(test, feature = "examples"))]
            Self::Fixture => crate::fixtures::chrome(),
        }
    }

    /// Home. `hint` names a state (`quiet`, `attention`) for the fixtures only; a live broker decides by its data.
    pub async fn home(&self, hint: Option<&str>) -> HomeView {
        match self {
            Self::Live(l) => {
                let _ = hint;
                l.home().await
            }
            #[cfg(any(test, feature = "examples"))]
            Self::Fixture => crate::fixtures::home(match hint {
                Some("quiet") => crate::model::HomeState::Quiet,
                Some("attention") => {
                    crate::model::HomeState::Attention(crate::fixtures::attention())
                }
                _ => crate::model::HomeState::Steady,
            }),
        }
    }

    /// Connect.
    pub async fn connect(&self) -> ConnectView {
        match self {
            Self::Live(l) => {
                let access = l.access();
                ConnectView {
                    listen: l.facts.bootstrap(),
                    loopback: l.facts.loopback(),
                    probe: l.prober.cached().await,
                    access,
                    snippets: snippets::for_address(&l.facts.bootstrap()),
                }
            }
            #[cfg(any(test, feature = "examples"))]
            Self::Fixture => crate::fixtures::connect(),
        }
    }

    /// The advertised-listener check, from the last result or a new one; `fresh` forces a new one.
    pub async fn probe(&self, fresh: bool) -> ProbeView {
        match self {
            Self::Live(l) if fresh => l.prober.run().await,
            Self::Live(l) => l.prober.cached().await,
            #[cfg(any(test, feature = "examples"))]
            Self::Fixture => crate::fixtures::probe_ok(),
        }
    }
}
