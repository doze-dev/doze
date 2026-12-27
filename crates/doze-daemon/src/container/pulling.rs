//! Where the waits go that can take minutes: a pull from a registry that says nothing, a container that is not ready yet.
//!
//! The daemon has few blocking threads (`entry.rs`), for work that is short. A wait on one of them is a wait for every
//! project the daemon serves, so these have a thread of their own, made for the wait and gone with it: a daemon that
//! waits for nothing has none. Nobody waits for them when the daemon ends.

use super::{ContainerPlanner, engine};
use doze_control::{PullingView, Timestamp};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{Notify, OwnedMutexGuard, Semaphore};

/// How many images are pulled at once; the next waits its turn without a thread.
const AT_ONCE: usize = 8;
static PLACES: Semaphore = Semaphore::const_new(AT_ONCE);

/// Runs `work`, which pulls an image, once it has a place. One who stops waiting before that never begins it; begun, it
/// goes on, and keeps its place until it ends.
///
/// # Errors
/// There is no thread to be had, or `work` panicked.
pub(crate) async fn pulling<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let place = PLACES.acquire().await.map_err(|e| e.to_string())?;
    on_its_own("pull", move || {
        let _place = place;
        work()
    })
    .await
}

/// Runs `work` on a thread of its own, called `name`.
///
/// # Errors
/// As [`pulling`].
pub(super) async fn on_its_own<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (tell, told) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            let _ = tell.send(work());
        })
        .map_err(|e| format!("no thread for the {name}: {e}"))?;
    told.await.map_err(|_| format!("the {name} broke off"))
}

/// The last pull that failed: when, and why.
pub(super) type Failed = Option<(Instant, String)>;

/// The image that is on its way for a container, from when it is asked for (it may wait for its place first) until it is
/// there or cannot be had: what those who wait for the container are told, and why their time does not count.
#[derive(Debug, Default)]
pub(super) struct OnItsWay {
    /// Each pull under way, by its number. There can be two: a start's own, and one for the container that is to take its
    /// place (`provide_in_place_of`).
    now: Mutex<BTreeMap<u64, PullingView>>,
    /// Told each time that is something else.
    moved: OnceLock<Arc<Notify>>,
}

impl OnItsWay {
    /// The one that began first, of those that go on.
    pub(super) fn now(&self) -> Option<PullingView> {
        crate::lock(&self.now).values().next().cloned()
    }

    /// From now on `who` is told when it moves.
    pub(super) fn tells(&self, who: &Arc<Notify>) {
        let _ = self.moved.set(who.clone());
    }

    fn has_moved(&self) {
        if let Some(who) = self.moved.get() {
            who.notify_one();
        }
    }

    /// `image` is on its way until what this answers is dropped.
    fn begins(self: &Arc<Self>, image: &str) -> Coming {
        let mut now = crate::lock(&self.now);
        let number = now.last_key_value().map_or(0, |(n, _)| n + 1);
        now.insert(
            number,
            PullingView {
                said: format!("pulling {image} · waiting for its turn"),
                since: Timestamp::from_system_time(SystemTime::now()),
            },
        );
        drop(now);
        self.has_moved();
        Coming {
            of: self.clone(),
            number,
        }
    }
}

/// How often those who look are told that an image got further.
const TOLD_EVERY: Duration = Duration::from_secs(1);

/// While the daemon runs: whoever follows its instances is told when an image of `all` begins to come, gets further, and is
/// there. Nothing else would tell them of one that no start waits for. It sleeps while nothing comes.
pub(crate) fn tell_of_images(
    engine: &doze_engine::Engine,
    all: &super::Containers,
) -> tokio::task::JoinHandle<()> {
    let (engine, moved) = (engine.clone(), all.images());
    doze_os::task::spawn(async move {
        loop {
            moved.notified().await;
            engine.nudge();
            tokio::time::sleep(TOLD_EVERY).await;
        }
    })
}

/// See [`OnItsWay::begins`].
struct Coming {
    of: Arc<OnItsWay>,
    number: u64,
}

impl Coming {
    /// It is this far.
    fn is(&self, said: String) {
        if let Some(now) = crate::lock(&self.of.now).get_mut(&self.number) {
            now.said = said;
        }
        self.of.has_moved();
    }
}

impl Drop for Coming {
    fn drop(&mut self) {
        crate::lock(&self.of.now).remove(&self.number);
        self.of.has_moved();
    }
}

/// What there is of a container before it is made ready.
enum There {
    Made(engine::Prepared),
    /// Its image, or an older container of it.
    Image,
    Nothing,
}

impl ContainerPlanner {
    /// [`ContainerPlanner::provide`] for a container that takes the place of `of`, which runs on: that one is said to have an
    /// image on its way.
    ///
    /// # Errors
    /// Why the image cannot be had.
    pub(crate) fn provide_in_place_of(&self, of: &ContainerPlanner) -> Result<(), String> {
        let mut coming = None;
        self.provide_saying(|said| {
            coming
                .get_or_insert_with(|| of.image.begins(&self.want.image))
                .is(said);
        })
    }

    /// Makes the container ready, and waits for its turn and its image without one of the daemon's threads. One pull runs
    /// for it at a time, that of a start which was given up too: the turn goes with the pull. Who waited while one failed is
    /// told that, and does not wait as long once more.
    pub(crate) async fn make_ready(&self) -> Result<engine::Prepared, String> {
        // First, so that nobody waits for a reset under way.
        if let Some(why) = self.half_reset() {
            return Err(why);
        }
        self.no_end_under_way().await;
        let from = Instant::now();
        let turn = self.making.clone().lock_owned().await;
        if let Some((_, why)) = turn.as_ref().filter(|(at, _)| *at > from) {
            return Err(why.clone());
        }
        let (turn, there) = self.briefly(turn, Self::there).await?;
        let turn = match there? {
            There::Made(p) => return Ok(p),
            There::Image => turn,
            There::Nothing => {
                let (me, mut turn) = (self.clone(), turn);
                let coming = self.image.begins(&self.want.image);
                let pulled = pulling(move || {
                    let done = me.provide_saying(|said| coming.is(said));
                    drop(coming);
                    *turn = done.clone().err().map(|why| (Instant::now(), why));
                    (done, turn)
                });
                let (done, turn) = pulled.await?;
                done?;
                turn
            }
        };
        self.briefly(turn, Self::prepare).await?.1
    }

    /// `look` on one of the daemon's blocking threads, which it holds for a moment; the turn stays taken until it is done.
    async fn briefly<T: Send + 'static>(
        &self,
        turn: OwnedMutexGuard<Failed>,
        look: fn(&Self) -> T,
    ) -> Result<(OwnedMutexGuard<Failed>, T), String> {
        let me = self.clone();
        doze_os::task::blocking(move || {
            let said = look(&me);
            (turn, said)
        })
        .await
        .map_err(|e| e.to_string())
    }

    /// Refused for what [`Self::prepare`] refuses, before anything is pulled for it.
    fn there(&self) -> Result<There, String> {
        super::mounted::there(&self.want)?;
        if let Some(p) = self.made() {
            return Ok(There::Made(p));
        }
        // Once in a daemon's life, for the container may be there from a doze that did not: its volumes are in the
        // engine, which another home's uninstall may take away.
        doze_names::known_homes::remember(&self.home);
        if let Some(why) = self.blocked_now() {
            return Err(why);
        }
        Ok(
            match engine::needs_image(&self.socket, &self.want, &self.any_image)? {
                true => There::Nothing,
                false => There::Image,
            },
        )
    }
}
