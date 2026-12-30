//! A project that uses shared containers: how its daemon asks for them. They are another daemon's ([`super::hidden`]), and
//! so is everything there is to know about one. What this side keeps, in memory, is the address it was told when it read
//! doze.hcl, because its apps were wired with that.
//!
//! - [`Joins`] answers the loader ([`doze_config::Shares`]): `share.join` by name and settings, which wakes nothing. One it
//!   cannot have does not keep the project down: it starts without it, and what needs it says why at its own start.
//! - [`Share`] is what the engine asks before each start of what needs it: `share.ready`, which wakes the container.
//!
//! Settings are said once, as doze.hcl is read. A running project asks for the container as it is: it goes on after somebody
//! agreed to other settings for all, until its own next start.

use super::hidden::{Again, Hidden, apart, leaving, said};
use super::own_name::Own;
use super::reached::At;
use super::renewed::{Known, News};
use doze_config::{
    Answer, Config, Differs, Instance, Joined, Named, SharedContainer, SharedSettings, Shares, Who,
};
use doze_control::{
    Error, InstanceView, Op, Request, ShareAnswer, ShareAsk, ShareDiffers, ShareProject, ShareView,
    fault,
};
use doze_engine::Endpoint;
use doze_engine::outside::{Outside, Ready, Unready};
use doze_engine::patience::unless_it_comes;
use doze_engine::stack::BoxFuture;
use doze_names::Registry;
use doze_order::Keyed;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;

/// How long a start waits for a shared container, and how often it asks meanwhile whether the image is still on its way,
/// which takes as long as the line needs. All else that takes time there has a limit of its own.
const READY_LIMIT: (Duration, Duration) = (Duration::from_secs(30 * 60), Duration::from_secs(60));

/// The state this daemon says of a shared container: that it is another's to say (`InstanceView::shared`).
const SHARED: &str = "shared";

/// What a project was told of each shared container it asked for, by the block that names it.
#[derive(Debug)]
pub(crate) struct Joins {
    hidden: Hidden,
    /// Where that daemon has its names.
    names: Registry,
    said: Mutex<BTreeMap<String, Said>>,
    shares: Mutex<Uses>,
}

/// One answer, and the question.
#[derive(Debug, Clone)]
struct Said {
    ask: ShareAsk,
    /// Where it is reached; or would be, when it was refused.
    told: At,
    own: Own,
    /// Why it was not to be had.
    refused: String,
}

/// The shared containers a stack uses, by the block that names each.
pub(crate) type Uses = BTreeMap<String, Arc<Share>>;

impl Joins {
    /// `exe` is the doze that starts the daemon for shared containers when there is none, and `version` this one's; `env` is
    /// read before this process's environment (a test's `DOZE_HOME`).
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
            names: Registry::open(&home, crate::names::OWNER),
            hidden: Hidden::of(&home, exe, version),
            said: Mutex::default(),
            shares: Mutex::default(),
        })
    }

    /// The daemon that is asked.
    pub(crate) fn hidden(&self) -> &Hidden {
        &self.hidden
    }

    /// What the engine asks for `i`, one the loader asked about; `None` for a block that shares nothing.
    pub(crate) fn share(&self, i: &Instance) -> Option<Arc<dyn Outside>> {
        i.shared()?;
        let said = crate::lock(&self.said).get(&i.name).cloned()?;
        let share = Arc::new(Share {
            hidden: self.hidden.clone(),
            block: i.name.clone(),
            ask: said.ask,
            ports: said.own.ports(&said.told.ports),
            told: said.told,
            given: AtomicBool::new(said.refused.is_empty()),
            own: said.own,
            unread: i.shared()?.unread.clone(),
            refused: Mutex::new(said.refused),
            known: Known::new(),
            news: watch::Sender::new(News::default()),
        });
        crate::lock(&self.shares).insert(i.name.clone(), share.clone());
        Some(share)
    }

    /// Every one the engine was given.
    pub(crate) fn uses(self) -> Uses {
        self.shares
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Shares for Joins {
    fn join(&self, who: Who<'_>, named: Named<'_>, shared: &SharedContainer) -> Answer {
        let ask = match asked_for(who, shared) {
            Ok(ask) => ask,
            Err(why) => return Answer::NotAvailable(why),
        };
        // The rest of the project starts all the same when it is refused: it may have been stopped for this start.
        let not = |why| {
            let common = shared.host(who.names);
            let at = At {
                address: shared.address(who.names),
                ports: shared.ports_at(&common),
            };
            (at, true, String::new(), why)
        };
        let asked = match &shared.unread {
            Some(why) => Err(why.clone()),
            None => self.hidden.join(&ask),
        };
        let (told, second, data, refused) = match asked {
            Ok(ShareAnswer::Given(v)) => (at(&v), v.second, v.data, String::new()),
            Ok(ShareAnswer::Differs(d, _)) => not(differs_said(&shared.name, &d, who.stack)),
            Err(why) => not(why),
        };
        let own = match second {
            true => Own::claimed(&self.names, named.host, &told.address),
            false => Own::none(&told.address),
        };
        if !refused.is_empty() {
            super::hidden::say(&refused);
        }
        let joined = Joined {
            address: own.address.clone(),
            ports: own.ports(&told.ports),
            data,
        };
        let said = Said {
            ask,
            told,
            own,
            refused,
        };
        crate::lock(&self.said).insert(named.block.to_owned(), said);
        Answer::Ready(joined)
    }
}

/// Where the daemon that runs it says it is.
fn at(v: &ShareView) -> At {
    At {
        address: v.address.clone(),
        ports: v.ports.clone(),
    }
}

/// Who asks for `shared`, and with which settings.
fn asked_for(who: Who<'_>, shared: &SharedContainer) -> Result<ShareAsk, String> {
    Ok(ShareAsk {
        project: super::project::of(who.stack, who.dir),
        name: shared.name.clone(),
        settings: serde_json::to_value(&shared.settings)
            .map_err(|_| format!("the settings of {} cannot be written down", shared.name))?,
        no_names: !who.names,
        ..ShareAsk::default()
    })
}

/// The answer as doze.hcl's own words are made from it.
pub(crate) fn in_words(d: &ShareDiffers) -> Differs {
    Differs {
        projects: d.projects.iter().map(|p| p.name.clone()).collect(),
        settings: d.settings.clone(),
        unwritten: super::words::unwritten(&d.projects),
        unseen: super::unseen::in_words(&d.unseen),
    }
}

/// The refusal and the ways out.
fn differs_said(name: &str, d: &ShareDiffers, stack: &str) -> String {
    let d = in_words(d);
    format!("{}: {}", d.sentence(name), d.fix(name, stack))
}

/// The shared containers where this stack's apps have them, by block, for a file read again while the stack runs.
#[derive(Debug)]
pub(crate) struct AsTold(BTreeMap<String, At>);

impl AsTold {
    pub(crate) fn of(uses: &Uses) -> AsTold {
        let told = uses.values();
        AsTold(
            told.map(|s| {
                let at = At {
                    address: s.own.address.clone(),
                    ports: s.ports.clone(),
                };
                (s.block.clone(), at)
            })
            .keyed(),
        )
    }
}

impl Shares for AsTold {
    fn join(&self, _: Who<'_>, named: Named<'_>, _: &SharedContainer) -> Answer {
        match self.0.get(named.block) {
            Some(at) => Answer::Ready(Joined {
                address: at.address.clone(),
                ports: at.ports.clone(),
                data: String::new(),
            }),
            None => Answer::NotAvailable("this stack does not use it yet".into()),
        }
    }
}

/// A shared container that a doze.hcl asks for.
#[derive(Debug)]
pub(crate) struct Wants<'a> {
    /// The block, as a person names it.
    pub(crate) block: String,
    pub(crate) ask: ShareAsk,
    pub(crate) settings: &'a SharedSettings,
    /// Why it cannot even be asked for.
    pub(crate) unread: Option<&'a str>,
}

/// Everything `cfg` shares.
pub(crate) fn asks(cfg: &Config) -> Result<Vec<Wants<'_>>, String> {
    let stack = cfg.stack();
    let who = Who {
        stack: &stack,
        dir: &cfg.dir,
        names: cfg.defaults.names,
    };
    let blocks = cfg.instances.iter().filter(|i| i.enabled);
    blocks
        .filter_map(|i| Some((i.title(), i.shared()?)))
        .map(|(block, shared)| {
            Ok(Wants {
                block,
                ask: asked_for(who, shared)?,
                settings: &shared.settings,
                unread: shared.unread.as_deref(),
            })
        })
        .collect()
}

/// A shared container this project uses.
#[derive(Debug)]
pub(crate) struct Share {
    pub(super) hidden: Hidden,
    /// The block of doze.hcl that names it.
    block: String,
    ask: ShareAsk,
    /// Where this project was told it is; when it was refused, where doze.hcl alone puts it.
    told: At,
    /// The daemon that runs it did say so.
    given: AtomicBool,
    /// What its apps were wired with: the same place.
    own: Own,
    /// And its other ports there, by name.
    ports: BTreeMap<String, String>,
    /// Why its `env_file` could not be read then: without what is in it, it is never asked for.
    unread: Option<String>,
    /// Why it was not to be had when doze.hcl was read, until it is.
    refused: Mutex<String>,
    pub(super) known: Known,
    pub(super) news: watch::Sender<News>,
}

impl Outside for Share {
    fn ready(&self) -> BoxFuture<'_, Result<Ready, Unready>> {
        Box::pin(async {
            let unready = |why: &str, lasts| Unready {
                why: format!("the shared {}: {why}", self.ask.name),
                lasts,
            };
            let ready = unless_it_comes(READY_LIMIT, self.readied(), || self.is_pulled()).await;
            ready
                .ok_or_else(|| unready(&format!("not ready within {:?}", READY_LIMIT.0), false))?
                .map_err(|e| unready(e.said(), matches!(e, Refused::Lasting(_))))
        })
    }

    fn data(&self) -> BoxFuture<'_, Result<String, String>> {
        Box::pin(async { Ok(self.asked(Op::ShareJoin).await?.data) })
    }

    fn endpoint(&self) -> Endpoint {
        Endpoint {
            backend: self.own.address.clone(),
        }
    }

    fn not_ours(&self) -> String {
        let name = &self.ask.name;
        format!(
            "{} is the shared container {name}, which other projects may be using. For all of them: doze containers sleep, restart, off or reset {name}",
            self.block
        )
    }
}

impl Share {
    /// The block of doze.hcl that names it.
    pub(crate) fn block(&self) -> &str {
        &self.block
    }

    /// Its name, which is the same in every project that uses it.
    pub(crate) fn name(&self) -> &str {
        &self.ask.name
    }

    pub(super) fn project(&self) -> &ShareProject {
        &self.ask.project
    }

    /// Where this project's apps reach it: at the stack's own name when it has one.
    pub(crate) fn address(&self) -> &str {
        &self.own.address
    }

    /// Where they reach its other ports, by name.
    pub(crate) fn ports(&self) -> &BTreeMap<String, String> {
        &self.ports
    }

    /// The host of that.
    pub(crate) fn host(&self) -> String {
        doze_config::split_host_port(self.address()).map_or_else(String::new, |(host, _)| host)
    }

    /// Who has the stack's own name for it, when another program does.
    pub(crate) fn name_held(&self) -> &str {
        &self.own.held
    }

    /// What this daemon says of it: which container it is and, unless it was refused, where it is and how a client
    /// connects, as of any container (`crate::view`). The state is the other daemon's to say.
    pub(crate) fn view(
        &self,
        l: Option<&crate::Labels>,
        names: Option<&doze_names::Peek>,
    ) -> InstanceView {
        let refused = crate::lock(&self.refused).clone();
        let bare = l.filter(|_| !refused.is_empty()).map(|l| crate::Labels {
            kind: l.kind.clone(),
            engine: l.engine.clone(),
            run: l.run.clone(),
            needs: l.needs.clone(),
            group: l.group.clone(),
            ..crate::Labels::default()
        });
        let shared_address = if refused.is_empty() && self.told.address != self.own.address {
            self.told.address.clone()
        } else {
            String::new()
        };
        InstanceView {
            shared_address,
            state: SHARED.into(),
            shared: self.ask.name.clone(),
            last_error: refused,
            ..crate::view::declared(&self.block, bare.as_ref().or(l), names)
        }
    }

    /// Awake, let through, and with the data that everything of this project that runs was started with.
    async fn readied(&self) -> Result<Ready, Refused> {
        self.had().await?;
        let mut changes = self.known.changes();
        loop {
            changes.borrow_and_update();
            let told = self.asked(Op::ShareReady).await?;
            if !self.is_at(&told) {
                // An app wired with the old one would sign in where somebody else listens by now.
                return Err(Refused::Lasting(self.moved()));
            }
            if self.known.admits(&told.data) {
                let why = Some(told.at_work).filter(|why| !why.is_empty());
                return Ok(Ready {
                    endpoint: self.endpoint(),
                    data: told.data,
                    at_work: why.map(|why| crate::container::at_work_said(&self.block, &why)),
                });
            }
            // What ran on the other data is being stopped (`super::renewed`); or this answer is from before.
            let _ = tokio::time::timeout(Duration::from_secs(1), changes.changed()).await;
        }
    }

    /// One that was refused when doze.hcl was read is asked for again, with its settings.
    async fn had(&self) -> Result<(), Refused> {
        if crate::lock(&self.refused).is_empty() {
            return Ok(());
        }
        self.joined_anew().await
    }

    /// Asked for with its settings, and what comes of it kept for all to see.
    async fn joined_anew(&self) -> Result<(), Refused> {
        let asked = self.joined().await;
        *crate::lock(&self.refused) = match &asked {
            Ok(()) => String::new(),
            Err(why) => why.said().to_owned(),
        };
        asked
    }

    /// Whether that daemon has it where this project's apps look for it.
    fn is_at(&self, v: &ShareView) -> bool {
        let same = at(v) == self.told;
        self.given.fetch_or(same, Ordering::SeqCst);
        same
    }

    /// Asked for as at the start of the project's daemon.
    async fn joined(&self) -> Result<(), Refused> {
        if let Some(why) = &self.unread {
            return Err(Refused::Lasting(why.clone()));
        }
        let hidden = self.hidden.clone();
        let mut ask = self.ask.clone();
        // What doze.hcl puts there is no reason for that daemon to have it there: it would be taken for its own word.
        if self.given.load(Ordering::SeqCst) {
            ask.was.clone_from(&self.told.address);
            ask.was_ports.clone_from(&self.told.ports);
        }
        let stack = ask.project.name.clone();
        let answer = apart(move || hidden.join(&ask)).await;
        match answer.map_err(Refused::Answered)? {
            ShareAnswer::Given(v) if self.is_at(&v) => Ok(()),
            ShareAnswer::Given(_) => Err(Refused::Lasting(self.moved())),
            ShareAnswer::Differs(d, _) => {
                Err(Refused::Lasting(differs_said(self.name(), &d, &stack)))
            }
        }
    }

    /// Whether it is still reached as it was when this project started, as the daemon that is there says. Wakes nothing,
    /// and starts no daemon: one that was stopped on purpose stays stopped. A daemon that does not know this project any
    /// more is asked as at a start.
    pub(super) async fn still(&self) -> Result<bool, Refused> {
        let hidden = self.hidden.clone();
        let c = apart(move || hidden.there()).await;
        let c = c.map_err(Refused::Unreached)?;
        match answer_of(&c, Op::ShareJoin, self.as_it_is()).await {
            Ok(told) => Ok(self.is_at(&told)),
            Err(e) => match Refused::of(&e) {
                Refused::NotAUser(_) => self.joined_anew().await.map(|()| true),
                other => Err(other),
            },
        }
    }

    /// Whether it is ready, asked of the daemon that is there: one that was stopped on purpose is not started for it.
    pub(super) async fn had_ready(&self) -> Result<(), Refused> {
        let hidden = self.hidden.clone();
        let c = apart(move || hidden.there()).await;
        let c = c.map_err(Refused::Unreached)?;
        let told = answer_of(&c, Op::ShareReady, self.as_it_is()).await;
        told.map(drop).map_err(|e| Refused::of(&e))
    }

    /// Whether its image is on its way, as the daemon that is there says.
    async fn is_pulled(&self) -> bool {
        let (hidden, name) = (self.hidden.clone(), self.ask.name.clone());
        let look = move || {
            let all = hidden.there()?.snapshot().map_err(|e| said(&e))?;
            Ok(all
                .instances
                .iter()
                .any(|v| v.name == name && v.pulling.is_some()))
        };
        apart(look).await.unwrap_or(false)
    }

    /// Said when it is not.
    pub(super) fn moved(&self) -> String {
        let ShareAsk { name, project, .. } = &self.ask;
        format!(
            "the shared {name} is not reached as it was when {} started. Run doze down, then doze up",
            project.name
        )
    }

    /// The question without settings: for the container as it is.
    fn as_it_is(&self) -> ShareAsk {
        ShareAsk {
            project: self.ask.project.clone(),
            name: self.ask.name.clone(),
            no_names: self.ask.no_names,
            opens_engine: self.hidden.opens_engine(),
            ..ShareAsk::default()
        }
    }

    /// `op`, asked of the next daemon when the one that was asked is ending or gone; and once more when it did not know
    /// this project.
    async fn asked(&self, op: Op) -> Result<ShareView, Refused> {
        let mut again = Again::new(true);
        let mut joined = false;
        loop {
            let hidden = self.hidden.clone();
            let c = apart(move || hidden.connect()).await;
            let c = c.map_err(Refused::Unreached)?;
            let e = match answer_of(&c, op, self.as_it_is()).await {
                Ok(told) => return Ok(told),
                Err(e) => e,
            };
            if let Some(wait) = again.after(&e) {
                tokio::time::sleep(wait).await;
                continue;
            }
            match Refused::of(&e) {
                Refused::NotAUser(_) if !joined => {
                    joined = true;
                    self.joined_anew().await?;
                }
                refused => return Err(refused),
            }
        }
    }
}

/// What the daemon at `c` answers, waited for without a limit of its own; given up when this is dropped.
async fn answer_of(
    c: &doze_control::Connection,
    op: Op,
    ask: ShareAsk,
) -> Result<ShareView, Error> {
    let r = c.send(Request::share(op, ask))?.response().await?;
    r.share
        .ok_or_else(|| Error::NoResponse(op.as_str().to_owned()))
}

/// Why a shared container was not had.
#[derive(Debug)]
pub(super) enum Refused {
    /// The daemon that runs it said so.
    Answered(String),
    /// Somebody has to change something first: it is reached another way than this project was told, is asked for with other
    /// settings than it has, or a person turned it off.
    Lasting(String),
    /// It does not know that this project uses it.
    NotAUser(String),
    /// It is on its way, and asked again it answers.
    NotYet(String),
    /// Nobody could be asked.
    Unreached(String),
}

impl Refused {
    /// One that makes room for a newer doze answers nothing about a container.
    fn of(e: &Error) -> Refused {
        match e {
            Error::Daemon { code, .. } if code == fault::NOT_A_USER => Refused::NotAUser(said(e)),
            Error::Daemon { code, .. } if code == fault::STARTING => Refused::NotYet(said(e)),
            Error::Daemon { code, .. } if code == fault::OFF => Refused::Lasting(said(e)),
            Error::Daemon { .. } if !leaving(e) => Refused::Answered(said(e)),
            _ => Refused::Unreached(said(e)),
        }
    }

    pub(super) fn said(&self) -> &str {
        match self {
            Refused::Answered(why)
            | Refused::Lasting(why)
            | Refused::NotAUser(why)
            | Refused::NotYet(why)
            | Refused::Unreached(why) => why,
        }
    }
}

impl From<Refused> for String {
    fn from(r: Refused) -> String {
        r.said().to_owned()
    }
}

#[cfg(all(test, unix))]
#[path = "using_tests.rs"]
pub(super) mod tests;
