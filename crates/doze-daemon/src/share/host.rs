//! The shared containers this daemon runs, added and changed while it runs. A project that asks for a name nobody has yet
//! gets its container added beside the others, whose connections go on as they were: nothing of theirs is stopped, closed
//! or bound again.
//!
//! One thing at a time for one name, whoever asks. It is added in this order, and on a failure taken back in reverse:
//!
//! 1. the record (`listed.rs`), on the disk;
//! 2. its data and its gate, the list that is followed, the engine and the labels;
//! 3. its front, which takes connections.
//!
//! One whose settings change keeps its front, unless its only project moves it to another port, so nobody else can take its port meanwhile; the containers engine makes it
//! again when it sees that it was made from something else, with the volumes it had.
//!
//! A daemon that stopped anywhere after 1 goes on from the record when it starts: it brings every container on it in by
//! the same way, before it answers anybody.

use super::absent::Absent;
use super::judge::{Not, Verdict, Wanted, Was};
use super::maker::{Made, Maker};
use super::{Shares, words};
use crate::Daemon;
use crate::live::RunAs;
use doze_config::Instance;
use doze_control::{ShareDiffers, UnseenVolume};
use doze_module_proto::network::MAIN;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::OwnedMutexGuard;

/// What the daemon of the shared containers has besides what it knows of them.
#[derive(Debug)]
pub(crate) struct Host {
    maker: Box<dyn Maker>,
    /// One turn for each name.
    turns: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// The ports that something else has, by the name of the container that is not here for it.
    held: Mutex<BTreeMap<String, Held>>,
}

/// A port of a container that something else has, and who. To look that up runs programs, so it is done once for each
/// holder, and once more when somebody asks.
#[derive(Debug)]
struct Held {
    port: u16,
    holder: Option<String>,
    looked: Instant,
}

/// An answer this young is told to whoever asks next, too.
const YOUNG: Duration = Duration::from_secs(2);

impl Host {
    pub(crate) fn new(maker: Box<dyn Maker>) -> Host {
        Host {
            maker,
            turns: Mutex::default(),
            held: Mutex::default(),
        }
    }

    /// How `i` is run. Nothing is made or started yet.
    pub(super) fn made(&self, i: &Instance, shares: &Shares) -> Result<Made, String> {
        self.maker.made(i, shares)
    }

    pub(super) async fn turn(&self, name: &str) -> OwnedMutexGuard<()> {
        let turn = crate::lock(&self.turns)
            .entry(name.to_owned())
            .or_default()
            .clone();
        turn.lock_owned().await
    }

    /// Somebody asks for `name`: they are told who holds its port now, not who did when it was tried last.
    pub(super) fn asked_for(&self, name: &str) {
        crate::lock(&self.held).retain(|n, h| n != name || h.looked.elapsed() < YOUNG);
    }

    /// Whether `name` waits for a port that something still has. It only tries to listen there.
    fn still_held(&self, name: &str) -> bool {
        let port = crate::lock(&self.held).get(name).map(|h| h.port);
        port.is_some_and(|p| !super::listed::nobody_has(p))
    }

    /// Why `name`, whose `port` something else has, is not here.
    async fn taken(&self, d: &Daemon, name: &str, port: u16) -> String {
        let known = |h: &&Held| h.port == port;
        let known = crate::lock(&self.held)
            .get(name)
            .filter(known)
            .map(|h| h.holder.clone());
        let holder = match known {
            Some(holder) => holder,
            None => {
                let of = d.clone();
                let who = d.heavy(move || crate::held::who(&of, port, true)).await;
                let holder = who.ok().flatten();
                let held = Held {
                    port,
                    holder: holder.clone(),
                    looked: Instant::now(),
                };
                crate::lock(&self.held).insert(name.to_owned(), held);
                holder
            }
        };
        words::port_taken(port, holder.as_deref())
    }
}

/// Why a project does not get a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum No {
    Differs(ShareDiffers),
    NotAUser(String),
    /// It cannot be had, in words.
    Why(String),
}

impl From<String> for No {
    fn from(why: String) -> No {
        No::Why(why)
    }
}

impl No {
    pub(super) fn of(no: Not, name: &str) -> No {
        match no {
            Not::AUser(why) => No::NotAUser(why),
            Not::Read(why) => No::Why(words::not_here(name, &why)),
        }
    }
}

/// How `w`'s container would be run with the settings it asks for, if there can be such a one.
fn made_of(host: &Host, shares: &Shares, w: &Wanted) -> Result<Option<Made>, String> {
    let Some(s) = &w.settings else {
        return Ok(None);
    };
    host.made(&s.instance(&w.name)?, shares).map(Some)
}

/// What `w` would get, and `w` with the volumes its settings would lose sight of. In its name's turn.
async fn judged(shares: &Shares, w: &Wanted, made: Option<&Made>) -> Result<(Verdict, Wanted), No> {
    let unread = |why: String| words::not_here(&w.name, &why);
    let no = |no| No::of(no, &w.name);
    let mut w = w.clone();
    let verdict = shares.would(&w).await.map_err(unread)?;
    // One whose settings cannot be read by this doze is made anew when that was agreed to, whatever is in it.
    let changes = matches!(verdict, Ok(Verdict::Change { .. } | Verdict::Differs(_)));
    let (Some(made), Some(asked), true) = (made, w.settings.clone(), changes) else {
        return Ok((verdict.map_err(no)?, w));
    };
    let Some(is) = shares.listed(&w.name).await? else {
        return Ok((verdict.map_err(no)?, w));
    };
    let (container, name) = (made.container.clone(), w.name.clone());
    w.unseen = doze_os::task::apart("look", move || {
        super::unseen::of(container.as_deref(), &name, &is.settings, &asked)
    })
    .await?;
    let verdict = shares.would(&w).await.map_err(unread)?;
    Ok((verdict.map_err(no)?, w))
}

/// The container `w` asks for here, and its project on the record; it is not woken.
///
/// One that others use too is changed only once its image and its volumes are there. The image can take minutes, so the
/// name's turn is let go meanwhile, and what `w` gets is judged anew after it: others may have come, or have changed it.
/// Until then nothing is on the record, and nothing was stopped.
///
/// # Errors
/// Why it cannot be had. Nothing of a first ask is left then, and one that was here is as it was.
pub(super) async fn joined(d: &Daemon, host: &Host, shares: &Shares, w: &Wanted) -> Result<(), No> {
    let mut turn = host.turn(&w.name).await;
    // Whether there can be such a container, before anything is written or stopped.
    let made = made_of(host, shares, w)?;
    let (mut verdict, mut asked) = judged(shares, w, made.as_ref()).await?;
    let unread = |why: String| words::not_here(&w.name, &why);
    if let Some(c) = made.as_ref().and_then(|m| m.container.clone())
        && for_others(&verdict)
    {
        let not = |why: String| No::Why(words::not_changed(&w.name, &why));
        drop(turn);
        let (image, runs) = (c.clone(), d.container(&w.name));
        let provide = move || match &runs {
            Some(runs) => image.provide_in_place_of(runs),
            None => image.provide(),
        };
        crate::container::pulling::pulling(provide)
            .await?
            .map_err(not)?;
        turn = host.turn(&w.name).await;
        (verdict, asked) = judged(shares, w, made.as_ref()).await?;
        if for_others(&verdict) {
            doze_os::task::apart("look", move || c.provide_volumes())
                .await?
                .map_err(not)?;
        }
    }
    let _turn = turn;
    let w = &asked;
    if let (Verdict::Change { .. }, Some(c)) = (&verdict, d.container(&w.name)) {
        let no = |why: String| No::Why(words::not_changed(&w.name, &why));
        not_cut(c).await.map_err(no)?;
    }
    let entered = shares.enter(w).await.map_err(unread)?;
    let did = entered.map_err(|no| No::of(no, &w.name))?;
    let had = match &did {
        Verdict::Differs(differs) => return Err(No::Differs(differs.clone())),
        Verdict::New | Verdict::Same { .. } => bring(d, host, shares, &w.name).await,
        Verdict::Change { was, .. } => change(d, host, shares, &w.name, was).await,
    };
    let Err(why) = had else {
        return Ok(());
    };
    let changed = matches!(did, Verdict::Change { .. });
    if let Err(e) = shares.take_back(w, did).await {
        crate::say::say(format_args!("taking back {}: {e}", w.name));
    }
    if changed && let Err(e) = bring(d, host, shares, &w.name).await {
        crate::say::say(format_args!("the shared container {}: {e}", w.name));
    }
    Err(No::Why(words::not_here(&w.name, &why)))
}

/// It changes what another project uses.
fn for_others(v: &Verdict) -> bool {
    matches!(v, Verdict::Change { others: true, .. })
}

/// What [`joined`] would say to `w`, and the volumes the container would lose sight of; nothing is changed.
///
/// # Errors
/// As [`joined`]'s.
pub(super) async fn would_join(
    d: &Daemon,
    host: &Host,
    shares: &Shares,
    w: &Wanted,
) -> Result<Vec<UnseenVolume>, No> {
    let _turn = host.turn(&w.name).await;
    let made = made_of(host, shares, w)?;
    let (verdict, asked) = judged(shares, w, made.as_ref()).await?;
    if let Verdict::Differs(differs) = verdict {
        return Err(No::Differs(differs));
    }
    if d.engine().get(&w.name).is_none()
        && let Some(live) = d.inner.live.as_ref()
        && let names = live.front().zone().addressing()
        && let Some(port) = shares.would_be_taken(&w.name, names).await?
    {
        let why = host.taken(d, &w.name, port).await;
        return Err(No::Why(words::not_here(&w.name, &why)));
    }
    Ok(asked.unseen)
}

/// What is needed to run `name` with `settings`.
struct Ready {
    inst: Instance,
    made: Made,
    /// On 127.0.0.1 too, beside its own address: each of its listeners that is.
    beside: BTreeMap<String, u16>,
    off: bool,
}

async fn ready(d: &Daemon, host: &Host, shares: &Shares, name: &str) -> Result<Ready, String> {
    let Some(live) = d.inner.live.as_ref() else {
        return Err("this daemon cannot add containers".into());
    };
    let listed = shares
        .listed(name)
        .await?
        .ok_or_else(|| words::unknown(name))?;
    let mut inst = listed.settings.read()?.instance(name)?;
    let made = host.made(&inst, shares)?;
    let mut beside = BTreeMap::new();
    if d.engine().get(name).is_none() {
        let names = live.front().zone().addressing();
        let placed = match shares.place(name, inst.port, names).await? {
            Ok(place) => {
                inst.port = place.port;
                beside.extend(place.beside.map(|port| (MAIN.to_owned(), port)));
                shares.place_ports(name, &inst, names).await?
            }
            Err(port) => Err(port),
        };
        match placed {
            Ok(ports) => {
                for p in &mut inst.ports {
                    p.port = ports.at.get(&p.name).copied().unwrap_or(p.port);
                }
                beside.extend(ports.beside);
                crate::lock(&host.held).remove(name);
            }
            // Nor is its name claimed, so it leads nowhere meanwhile.
            Err(port) => return Err(host.taken(d, name, port).await),
        }
    }
    Ok(Ready {
        inst,
        made,
        beside,
        off: listed.off,
    })
}

/// Has the container `name` of the record here, if it is not yet. While it is not, everybody sees why.
pub(super) async fn bring(
    d: &Daemon,
    host: &Host,
    shares: &Shares,
    name: &str,
) -> Result<(), String> {
    if d.engine().get(name).is_some() {
        return Ok(());
    }
    let brought = added(d, host, shares, name).await;
    let absent = brought.as_ref().err().map(|why| Absent {
        why: why.clone(),
        again: shares.readable(name),
    });
    shares.absent(name, absent);
    brought
}

async fn added(d: &Daemon, host: &Host, shares: &Shares, name: &str) -> Result<(), String> {
    let Ready {
        inst,
        made,
        beside,
        off,
    } = ready(d, host, shares, name).await?;
    let container = made.container;
    shares.put(name, made.data);
    if let Some(c) = &container {
        d.inner.containers.add(c.clone()).await;
    }
    let run_as = RunAs {
        planner: made.planner,
        off,
        localhost: beside.clone(),
    };
    let added = crate::live::add_planned(d, inst, run_as).await;
    // Those are only tried for, and something may have come since they were free.
    let front = d.inner.live.as_ref().map(crate::live::Live::front);
    let has = front.map(|f| f.localhosts(name)).unwrap_or_default();
    let lost = beside.into_iter().filter(|_| added.is_ok());
    let lost = lost
        .map(|(listener, port)| (has.get(&listener), port))
        .find(|(at, port)| at.is_none_or(|at| !at.ends_with(&format!(":{port}"))))
        .map(|(_, port)| port);
    let added = match lost {
        Some(port) => {
            crate::live::remove(d, name).await;
            Err(host.taken(d, name, port).await)
        }
        None => added,
    };
    if let Err(why) = added {
        d.inner.containers.remove(name);
        shares.take(name);
        return Err(why);
    }
    // Before anything can start on what an earlier daemon was stopped in the middle of deleting.
    if let Some(c) = &container {
        crate::resets_owed::finish_one(d, c).await;
    }
    // Its image pulled and the container made, while its first project still starts.
    if let Some(c) = container.filter(|_| !crate::asleep::is()) {
        crate::container::prepare_all(&[c]);
    }
    Ok(())
}

/// Refuses while its first start is at work: it would be stopped for other settings, and cut.
async fn not_cut(c: Arc<crate::container::ContainerPlanner>) -> Result<(), String> {
    match doze_os::task::apart("look", move || c.sets_up()).await? {
        true => Err(String::from(
            "it has not finished its first start, which other settings would cut. Wait for that, or put it to sleep first: its next start then asks what becomes of its data",
        )),
        false => Ok(()),
    }
}

/// Has the container `name` run with what the record says now, and not with what it `was` made with.
async fn change(
    d: &Daemon,
    host: &Host,
    shares: &Shares,
    name: &str,
    was: &Was,
) -> Result<(), String> {
    if d.engine().get(name).is_none() {
        return bring(d, host, shares, name).await;
    }
    let Ready { inst, made, .. } = ready(d, host, shares, name).await?;
    let moves = shares.of(name, |s| (s.port, s.named)) == Some((None, None));
    let was = was.settings.read()?.instance(name)?;
    if moves || (was.protocol, &was.ports) != (inst.protocol, &inst.ports) {
        // It listens somewhere else or in another way, so its front is made again too.
        let gone = crate::live::remove(d, name).await;
        if !gone.ok {
            return Err(gone.error);
        }
        return bring(d, host, shares, name).await;
    }
    let container = made.container;
    let run_as = RunAs {
        planner: made.planner,
        off: d.engine().get(name).is_some_and(|i| i.off),
        localhost: BTreeMap::new(),
    };
    let meanwhile = async {
        shares.put(name, made.data);
        if let Some(c) = &container {
            d.inner.containers.add(c.clone()).await;
        }
    };
    crate::live::replace_planned(d, inst, run_as, meanwhile).await?;
    if let Some(c) = container {
        crate::container::prepare_all(&[c]);
    }
    Ok(())
}

/// How long until the containers that could not be brought are tried again, the first time and at most: it doubles. Who asks
/// for one is not made to wait for it, for each ask tries at once.
pub(super) const AGAIN: Duration = Duration::from_secs(2);
const AT_MOST: Duration = Duration::from_secs(30);

/// Every container of the record brought here, before the daemon answers anybody. One that cannot be is said, and tried
/// again when a project asks for it, and by itself.
pub(crate) async fn bring_all(d: &Daemon) {
    let (Some(host), Some(shares)) = (&d.inner.host, &d.inner.shares) else {
        return;
    };
    doze_os::task::spawn(go_on(Arc::downgrade(&d.inner), shares.0.absent.subscribe()));
    let names = match shares.names().await {
        Ok(names) => names,
        Err(why) => {
            shares.began();
            return crate::say::say(format_args!("{why}"));
        }
    };
    for name in names {
        if let Err(why) = bring_one(d, host, shares, &name).await {
            crate::say::say(format_args!("the shared container {name}: {why}"));
        }
    }
    shares.began();
}

async fn bring_one(d: &Daemon, host: &Host, shares: &Shares, name: &str) -> Result<(), String> {
    let _turn = host.turn(name).await;
    match shares.listed(name).await {
        // Deleted meanwhile.
        Ok(None) => {
            shares.absent(name, None);
            Ok(())
        }
        _ => bring(d, host, shares, name).await,
    }
}

/// The names of those that are tried again.
fn waiting(all: &BTreeMap<String, Absent>) -> BTreeSet<String> {
    let again = all.iter().filter(|(_, a)| a.again);
    again.map(|(name, _)| name.clone()).collect()
}

/// Tries those that are not here again and again, with each reason said once. It ends with the daemon.
async fn go_on(
    d: Weak<crate::Inner>,
    mut absent: tokio::sync::watch::Receiver<BTreeMap<String, Absent>>,
) {
    let mut wait = AGAIN;
    let mut known = BTreeSet::new();
    loop {
        let now = match absent.wait_for(|all| !waiting(all).is_empty()).await {
            Ok(all) => waiting(&all),
            Err(_) => return,
        };
        if !now.is_subset(&known) {
            wait = AGAIN;
        }
        known = now;
        let another = absent.wait_for(|all| !waiting(all).is_subset(&known));
        if tokio::time::timeout(wait, another).await.is_ok() {
            continue;
        }
        wait = (wait * 2).min(AT_MOST);
        let Some(d) = d.upgrade().map(|inner| Daemon {
            inner,
            limits: crate::Limits::default(),
        }) else {
            return;
        };
        let (Some(host), Some(shares)) = (&d.inner.host, &d.inner.shares) else {
            return;
        };
        let Some(_inside) = d.inner.door.enter() else {
            return;
        };
        let missing = absent.borrow().clone();
        let missing = missing.into_iter().filter(|(_, a)| a.again);
        for (name, said) in missing.filter(|(name, _)| !host.still_held(name)) {
            match bring_one(&d, host, shares, &name).await {
                Ok(()) if d.engine().get(&name).is_some() => {
                    crate::say::say(format_args!("the shared container {name} is here again"));
                }
                Err(why) if why != said.why => {
                    crate::say::say(format_args!("the shared container {name}: {why}"));
                }
                _ => {}
            }
        }
    }
}

impl Daemon {
    /// This is the daemon of the shared containers: what is known of them, and what runs them. Before
    /// [`Daemon::serve`] and before it is cloned.
    #[must_use]
    pub(crate) fn sharing(mut self, shares: Shares, maker: Box<dyn Maker>) -> Daemon {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            let gates = inner.live.as_ref().map(|l| l.front().gates().clone());
            shares.attach(&inner.engine, &gates.unwrap_or_default());
            inner.shares = Some(shares);
            inner.host = Some(Host::new(maker));
        }
        self
    }
}

#[cfg(all(test, unix))]
#[path = "host_tests.rs"]
mod tests;
