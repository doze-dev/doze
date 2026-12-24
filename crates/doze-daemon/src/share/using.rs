//! A stack that has parts of shared containers: how its daemon asks for them. The containers are another daemon's
//! ([`super::hidden`]), and so is everything there is to know about a part; nothing of it is written down here. What
//! this side keeps, in memory, is the address and the URL it was told when it read doze.hcl, because its apps were
//! wired with those.
//!
//! - [`Joins`] answers the loader ([`doze_config::Shares`]): `share.join`, which wakes nothing.
//! - [`Part`] is what the engine asks before each start of what needs it: `share.ready`, which wakes the container and
//!   makes the part.
//!
//! The URL has a password in it. It goes into the environment of the processes doze.hcl gives it to and nowhere else.

use super::fresh::Gate;
use super::hidden::{Again, Hidden, apart, leaving, said};
use doze_config::{Config, Instance, Joined, SharedImage, Shares, Who};
use doze_control::{Error, InstanceView, Op, ShareAsk, ShareView};
use doze_engine::Endpoint;
use doze_engine::outside::{Outside, Ready};
use doze_engine::stack::BoxFuture;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long a start waits for a shared container: its first one also fetches the image.
const READY_LIMIT: Duration = Duration::from_secs(30 * 60);

/// The state this daemon says of a shared container: that it is another's to say (`InstanceView::shared`).
const SHARED: &str = "shared";

/// What a stack was told of each shared container it uses, by the image doze.hcl names.
#[derive(Debug)]
pub(crate) struct Joins {
    hidden: Hidden,
    told: Mutex<BTreeMap<String, (ShareAsk, Joined)>>,
    parts: Mutex<Uses>,
}

/// This stack's parts of shared containers, by the block that asks for each.
pub(crate) type Uses = BTreeMap<String, Arc<Part>>;

impl Joins {
    /// For a stack read with `env` before this process's environment (a test's `DOZE_HOME`); `exe` is the doze that
    /// starts the daemon for shared containers when there is none, and `version` this one's.
    pub(crate) fn new(
        env: &BTreeMap<String, String>,
        exe: PathBuf,
        version: &str,
    ) -> Result<Joins, String> {
        let home = match env.get("DOZE_HOME").filter(|h| !h.is_empty()) {
            Some(home) => PathBuf::from(home),
            None => doze_os::home::doze_home().map_err(|e| format!("the doze home: {e}"))?,
        };
        Ok(Joins {
            hidden: Hidden::of(&home, exe, version),
            told: Mutex::default(),
            parts: Mutex::default(),
        })
    }

    /// Asks for every part `cfg` (read without asking) says it uses: whether it can be had, before a daemon that runs
    /// the stack now is stopped for a new one that would be refused. `Err` names the block.
    pub(crate) fn all_of(&self, cfg: &Config) -> Result<(), String> {
        let stack = cfg.stack();
        let who = Who {
            stack: &stack,
            dir: &cfg.dir,
            names: cfg.defaults.names,
        };
        for i in cfg.instances.iter().filter(|i| i.enabled) {
            if let Some(image) = i.shared() {
                self.join(who, image)
                    .map_err(|why| format!("{}: {why}", i.title()))?;
            }
        }
        Ok(())
    }

    /// What the engine asks for `i`, one the loader asked about; `None` for a block that uses nothing shared.
    pub(crate) fn part(&self, i: &Instance) -> Option<Arc<dyn Outside>> {
        let image = i.shared()?;
        let (ask, given) = crate::lock(&self.told).get(&image.to_string()).cloned()?;
        let part = Arc::new(Part {
            hidden: self.hidden.clone(),
            block: i.name.clone(),
            ask,
            given,
            gate: Gate::new(),
        });
        crate::lock(&self.parts).insert(i.name.clone(), part.clone());
        Some(part)
    }

    /// Every part the engine was given.
    pub(crate) fn parts(self) -> Uses {
        self.parts
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Shares for Joins {
    fn join(&self, who: Who<'_>, image: &SharedImage) -> Result<Option<Joined>, String> {
        let ask = ShareAsk {
            image: image.to_string(),
            stack: who.stack.to_owned(),
            dir: who.dir.to_owned(),
            no_names: !who.names,
            forget: false,
        };
        let mut again = Again::new(true);
        let told = loop {
            match self.hidden.connect()?.share(Op::ShareJoin, ask.clone()) {
                Ok(told) => break told,
                Err(e) => match again.after(&e) {
                    Some(wait) => std::thread::sleep(wait),
                    None => return Err(said(&e)),
                },
            }
        };
        let joined = joined(told);
        crate::lock(&self.told).insert(image.to_string(), (ask, joined.clone()));
        Ok(Some(joined))
    }
}

fn joined(told: ShareView) -> Joined {
    Joined {
        address: told.address,
        url: told.url,
    }
}

/// This stack's part of one shared container.
#[derive(Debug)]
pub(crate) struct Part {
    pub(super) hidden: Hidden,
    /// The block of doze.hcl that asks for it.
    block: String,
    pub(super) ask: ShareAsk,
    /// What this stack's apps were wired with.
    given: Joined,
    /// Closed while the part is being reset.
    pub(super) gate: Gate,
}

impl Outside for Part {
    fn ready(&self) -> BoxFuture<'_, Result<Ready, String>> {
        Box::pin(async {
            let named = |why: String| format!("the shared {}: {why}", self.ask.image);
            let told = tokio::time::timeout(
                READY_LIMIT,
                self.gate
                    .through(|| self.asked(Op::ShareReady, Again::new(true))),
            )
            .await
            .map_err(|_| named(format!("not ready within {READY_LIMIT:?}")))?
            .map_err(|e| named(e.into()))?;
            let data = told.made.clone();
            if joined(told) != self.given {
                // An app started with the old one would sign in where another stack's data may be by now.
                return Err(self.moved());
            }
            Ok(Ready {
                endpoint: self.endpoint(),
                data,
            })
        })
    }

    fn data(&self) -> BoxFuture<'_, Result<String, String>> {
        Box::pin(async {
            let told = self
                .gate
                .through(|| self.asked(Op::ShareJoin, Again::new(true)))
                .await?;
            Ok(told.made)
        })
    }

    fn endpoint(&self) -> Endpoint {
        Endpoint {
            backend: self.given.address.clone(),
        }
    }

    fn not_ours(&self) -> String {
        format!(
            "{} is the shared {}, which other projects may be using: it sleeps by itself when nobody is connected to it",
            self.block, self.ask.image
        )
    }
}

impl Part {
    /// The block of doze.hcl that asks for it.
    pub(crate) fn block(&self) -> &str {
        &self.block
    }

    /// What this daemon says of it: which container it is and where. The state is the other daemon's to say, and no URL is
    /// shown, as it has a password in it.
    pub(crate) fn view(&self, l: Option<&crate::Labels>) -> InstanceView {
        InstanceView {
            name: self.block.clone(),
            kind: "container".into(),
            engine: "containers".into(),
            run: self.ask.image.clone(),
            state: SHARED.into(),
            shared: self.ask.image.clone(),
            address: self.given.address.clone(),
            needs: l.map(|l| l.needs.clone()).unwrap_or_default(),
            declared: true,
            ..InstanceView::default()
        }
    }

    /// `share.reset`: its data deleted, and the part made again. Asked once: when the daemon goes away before it answers,
    /// nobody here knows how far it got. It knows, and goes on when it is asked for the part again.
    pub(super) async fn renewed(&self) -> Result<(), String> {
        self.asked(Op::ShareReset, Again::new(false))
            .await
            .map(drop)
            .map_err(String::from)
    }

    /// Whether it is still reached as it was when this stack started, as the daemon that is there says. Wakes nothing,
    /// and starts no daemon: one that was stopped on purpose stays stopped.
    pub(super) async fn still(&self) -> Result<bool, Refused> {
        let ask = || async {
            let hidden = self.hidden.clone();
            let there = apart(move || hidden.there());
            let c = there.await.map_err(Refused::Unreached)?;
            let told = c.share_when_done(Op::ShareJoin, self.ask.clone()).await;
            told.map_err(|e| Refused::of(&e))
        };
        let told = self.gate.through(ask).await?;
        Ok(joined(told) == self.given)
    }

    /// Said when it is not.
    pub(super) fn moved(&self) -> String {
        format!(
            "the shared {}: it is not reached as it was when {} started. Run doze down, then doze up",
            self.ask.image, self.ask.stack
        )
    }

    /// `op`, asked of the next daemon when `again` says so.
    async fn asked(&self, op: Op, mut again: Again) -> Result<ShareView, Refused> {
        loop {
            let hidden = self.hidden.clone();
            let c = apart(move || hidden.connect())
                .await
                .map_err(Refused::Unreached)?;
            match c.share_when_done(op, self.ask.clone()).await {
                Ok(told) => return Ok(told),
                Err(e) => match again.after(&e) {
                    Some(wait) => tokio::time::sleep(wait).await,
                    None => return Err(Refused::of(&e)),
                },
            }
        }
    }
}

/// Why a part was not had.
#[derive(Debug)]
pub(super) enum Refused {
    /// The daemon that has it said so.
    Answered(String),
    /// Nobody could be asked.
    Unreached(String),
}

impl Refused {
    /// One that makes room for a newer doze answers nothing about a part.
    fn of(e: &Error) -> Refused {
        match e {
            Error::Daemon { .. } if !leaving(e) => Refused::Answered(said(e)),
            _ => Refused::Unreached(said(e)),
        }
    }
}

impl From<Refused> for String {
    fn from(r: Refused) -> String {
        match r {
            Refused::Answered(why) | Refused::Unreached(why) => why,
        }
    }
}

#[cfg(all(test, unix))]
#[path = "using_tests.rs"]
mod tests;
