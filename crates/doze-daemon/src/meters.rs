//! What each running instance costs (Go's `daemon/meters.go` and the meters of `Status`): its resident memory, the CPU
//! of its process tree, its connections, and for an app, service or task the processes under it. Read through
//! [`doze_os::meters`]: the instances' own process trees, read in-process. A container's are the containers engine's to
//! say ([`crate::container::usage`]), and its process here, which is doze's own, is not counted as it.
//!
//! Recent readings are kept (Go's ring: 240 frames, readings closer than 800 ms are one), so a screen that subscribes
//! starts with the last minutes instead of an empty chart. With no subscriber the daemon reads every 30 s (Go: 5 s),
//! and only while something runs; a subscriber's own readings fill the ring at its rate.

use crate::Daemon;
use crate::container::usage::Usage;
use doze_control::{Frame, InstanceView, ProcView, StatView, Timestamp};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

const KEPT: usize = 240;
/// Unwatched, a reading for the ring this often: enough for a chart that opens to start with the last two hours (240
/// readings), without the daemon waking every few seconds around the clock to read processes nobody looks at.
const UNWATCHED_GAP: Duration = Duration::from_secs(30);
const DEDUPE: Duration = Duration::from_millis(800);

/// The kept readings and how many subscribers read their own.
#[derive(Debug, Default)]
pub(crate) struct Ring {
    /// Each kept reading with the monotonic instant it was kept: what spacing and scheduling go by, so a wall clock
    /// that jumps back does not stall the ring (the frame carries its wall time for screens).
    frames: Mutex<VecDeque<(Instant, Frame)>>,
    watchers: AtomicUsize,
}

impl Ring {
    /// Keeps `f` (without the processes under each app), unless a reading was kept a moment before it.
    pub(crate) fn record(&self, f: &Frame) {
        if f.stats.is_empty() {
            return;
        }
        let at = Instant::now();
        let mut frames = crate::lock(&self.frames);
        if let Some((last, _)) = frames.back()
            && at.saturating_duration_since(*last) < DEDUPE
        {
            return;
        }
        let mut kept = f.clone();
        for s in &mut kept.stats {
            s.children.clear();
        }
        frames.push_back((at, kept));
        while frames.len() > KEPT {
            frames.pop_front();
        }
    }

    /// The kept readings, oldest first.
    pub(crate) fn history(&self) -> Vec<Frame> {
        crate::lock(&self.frames)
            .iter()
            .map(|(_, f)| f.clone())
            .collect()
    }

    fn last_at(&self) -> Option<Instant> {
        crate::lock(&self.frames).back().map(|(at, _)| *at)
    }

    /// A subscriber reads its own while the returned guard lives.
    pub(crate) fn watch(&self) -> Watching<'_> {
        self.watchers.fetch_add(1, Ordering::SeqCst);
        Watching(self)
    }
}

/// See [`Ring::watch`].
#[derive(Debug)]
pub(crate) struct Watching<'a>(&'a Ring);

impl Drop for Watching<'_> {
    fn drop(&mut self) {
        self.0.watchers.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Whether an instance shows the processes under it: what doze runs from a command (an app, service or task; a
/// module's own processes are its business, as Go showed them only for apps).
fn shows_children(d: &Daemon, name: &str) -> bool {
    d.label(name).is_some_and(|l| !l.kind.is_empty())
}

fn proc_view(n: &doze_os::meters::Node) -> ProcView {
    ProcView {
        pid: i64::from(n.proc.pid),
        rss: i64::try_from(n.proc.rss).unwrap_or(i64::MAX),
        cpu: n.proc.cpu,
        cmd: n.proc.cmd.clone(),
        depth: i64::from(n.depth),
    }
}

/// What the containers among `running` use; one that is not in the answer has no figure yet.
async fn containers<'a>(
    d: &Daemon,
    running: impl Iterator<Item = &'a str> + Clone,
) -> Option<BTreeMap<String, Usage>> {
    let all = &d.inner.containers;
    let awake: Vec<_> = all
        .iter()
        .filter(|p| running.clone().any(|n| n == p.want().block))
        .cloned()
        .collect();
    if awake.is_empty() {
        return None;
    }
    Some(d.inner.usage.of(&awake).await)
}

fn is_container(d: &Daemon, name: &str) -> bool {
    d.inner.containers.iter().any(|p| p.want().block == name)
}

fn bytes(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// The meters of every running instance now, as a `stats` frame stamped with the time it was read.
pub(crate) async fn sample(d: &Daemon) -> Frame {
    let running: Vec<_> = d
        .engine()
        .snapshot()
        .into_iter()
        .filter(|i| i.state.running() && i.pid != 0)
        .collect();
    let pids: Vec<u32> = running.iter().map(|i| i.pid).collect();
    let used = containers(d, running.iter().map(|i| i.name.as_str())).await;
    let meters = doze_os::meters::sample(&pids).await;
    let at = SystemTime::now();
    let stats = running
        .into_iter()
        .map(|i| {
            if is_container(d, &i.name) {
                let u = used.as_ref().and_then(|u| u.get(&i.name));
                let u = u.copied().unwrap_or_default();
                return StatView {
                    name: i.name,
                    pid: i64::from(i.pid),
                    ram: bytes(u.memory_bytes),
                    cpu: u.cpu,
                    conns: i64::from(i.conns),
                    children: Vec::new(),
                };
            }
            let m = meters.get(&i.pid).cloned().unwrap_or_default();
            let children = if shows_children(d, &i.name) {
                m.children.iter().map(proc_view).collect()
            } else {
                Vec::new()
            };
            StatView {
                name: i.name,
                pid: i64::from(i.pid),
                ram: i64::try_from(m.rss).unwrap_or(i64::MAX),
                cpu: m.cpu,
                conns: i64::from(i.conns),
                children,
            }
        })
        .collect();
    Frame {
        topic: "stats".into(),
        at: Timestamp::from_system_time(at),
        stats,
        ..Frame::default()
    }
}

/// Fills each running view's `ram`, `cpu` and (an app's) `children` (Go's `Status`).
pub(crate) async fn fill(d: &Daemon, views: &mut [InstanceView]) {
    let pids: Vec<u32> = views
        .iter()
        .filter_map(|v| u32::try_from(v.pid).ok().filter(|p| *p != 0))
        .collect();
    let up: Vec<String> = views
        .iter()
        .filter(|v| v.pid != 0)
        .map(|v| v.name.clone())
        .collect();
    let used = containers(d, up.iter().map(String::as_str)).await;
    let meters = doze_os::meters::sample(&pids).await;
    for v in views {
        if is_container(d, &v.name) {
            if let Some(u) = used.as_ref().and_then(|u| u.get(&v.name)) {
                (v.ram, v.cpu) = (bytes(u.memory_bytes), u.cpu);
            }
            continue;
        }
        let Some(m) = u32::try_from(v.pid).ok().and_then(|p| meters.get(&p)) else {
            continue;
        };
        v.ram = i64::try_from(m.rss).unwrap_or(i64::MAX);
        v.cpu = m.cpu;
        if shows_children(d, &v.name) {
            v.children = m.children.iter().map(proc_view).collect();
        }
    }
}

/// Go's `runMeters` (every 5 s there): every [`UNWATCHED_GAP`] while nobody subscribes and something runs, a reading
/// for the ring. It sleeps until the next reading is due rather than looking every few seconds whether one is, and
/// while nothing runs it waits for the instances to change: an idle stack with everything asleep sets no timer here.
pub(crate) async fn keep(d: Daemon) {
    let mut changes = d.engine().changes();
    let ring = &d.inner.meters;
    loop {
        let due_in = ring
            .last_at()
            .map(|at| (at + UNWATCHED_GAP).saturating_duration_since(Instant::now()))
            .filter(|w| !w.is_zero());
        if let Some(wait) = due_in {
            tokio::time::sleep(wait).await;
            continue;
        }
        if ring.watchers.load(Ordering::SeqCst) > 0 {
            // A subscriber's own readings fill the ring meanwhile.
            tokio::time::sleep(UNWATCHED_GAP).await;
            continue;
        }
        if !d.engine().snapshot().iter().any(|i| i.pid != 0) {
            if changes.changed().await.is_err() {
                return;
            }
            continue;
        }
        let f = sample(&d).await;
        ring.record(&f);
        // Even when there was nothing to keep (no reading was recorded), the next look is a gap away.
        tokio::time::sleep(UNWATCHED_GAP).await;
    }
}
