//! Needs you on the window: the list (`doze_desk::attention`), built off the UI thread from the hub and
//! the facts each time the hub moves, kept steady by Go's rules; alerts for red items that appear while the window is
//! open (Go's `gotAttention`: the first build only primes, at most three, none while the bell is open); and what
//! happened while the window was closed, said once. What acting knows goes in too: a stack action that failed is an
//! item until dismissed or tried again, and a stack mid-action carries its items as they were (Go's steadiness).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, SystemTime};

use doze_desk::StackView;
use doze_desk::act::Left;
use doze_desk::attention::{
    self as attention, Attention, Item, MachinePart, StackFacts, Steady, away::Away,
};
use gpui::{AsyncApp, Context, Entity, WeakEntity};

use super::{Root, Screen};
use crate::act::Acting;
use crate::aside::Aside as _;
use crate::facts::Facts;

/// How long an item waiting out its grace or its "fixed" waits before the list is built again.
const LOOK_AGAIN: Duration = Duration::from_secs(3);

/// The window's Needs you.
pub(crate) struct Attn {
    facts: Entity<Facts>,
    steady: Steady,
    /// The list as last built.
    pub(crate) list: Attention,
    not_now: BTreeMap<String, String>,
    /// Every red item seen (`id|print`), so only a new one alerts; `None` until the first build primes it.
    seen: Option<HashSet<String>>,
    /// The alerts shown, oldest first.
    pub(crate) alerts: Vec<Item>,
    /// When the window last closed, until the first build says what happened since.
    away_since: Option<SystemTime>,
    pub(crate) away: Option<Away>,
    building: bool,
    dirty: bool,
    timer: bool,
    /// The machine's parts as a shot stages them, in place of doctor's.
    pub(crate) parts: Option<Vec<MachinePart>>,
    /// The machine's parts Needs you was last built from: the status bar's Names part counts the same fold.
    pub(crate) machine: Vec<MachinePart>,
    /// Acting's facts as last built from.
    acting: Acting,
}

impl Attn {
    pub(crate) fn new(facts: Entity<Facts>) -> Attn {
        Attn {
            facts,
            steady: Steady::default(),
            list: Attention::default(),
            not_now: crate::prefs::recall::not_now(),
            seen: None,
            alerts: Vec::new(),
            away_since: crate::prefs::recall::take_window_closed(),
            away: None,
            building: false,
            dirty: false,
            timer: false,
            parts: None,
            machine: Vec::new(),
            acting: Acting::default(),
        }
    }

    /// Puts an item aside until what it says changes.
    pub(super) fn put_aside(&mut self, it: &Item) {
        attention::not_now(&mut self.not_now, &it.id, Some(&it.print));
        crate::prefs::recall::save_not_now(&self.not_now);
        self.alerts.retain(|a| a.id != it.id);
    }

    /// Items of the stack `key` leave without "fixed": the person dismissed or removed them.
    pub(crate) fn quiet(&mut self, key: &str) {
        self.steady.quiet(|i| i.key == key);
    }

    /// Takes a new list: what alerts, what is kept.
    fn take(&mut self, a: Attention, bell_open: bool) -> bool {
        let red: Vec<&Item> = a.items.iter().filter(|i| i.red && !i.fixed).collect();
        let print = |i: &Item| format!("{}|{}", i.id, i.print);
        let fresh: Vec<Item> = match &self.seen {
            Some(seen) => red
                .iter()
                .filter(|i| !seen.contains(&print(i)))
                .map(|i| (*i).clone())
                .collect(),
            None => Vec::new(),
        };
        let live: HashSet<&str> = red.iter().map(|i| i.id.as_str()).collect();
        let mut alerts: Vec<Item> = self
            .alerts
            .iter()
            .filter(|x| live.contains(x.id.as_str()))
            .map(|x| {
                red.iter()
                    .find(|i| i.id == x.id)
                    .map_or_else(|| x.clone(), |i| (*i).clone())
            })
            .collect();
        alerts.extend(
            fresh
                .into_iter()
                .filter(|f| !self.alerts.iter().any(|x| x.id == f.id)),
        );
        if bell_open {
            alerts.clear();
        }
        let skip = alerts.len().saturating_sub(3);
        alerts.drain(..skip);
        let seen = self.seen.get_or_insert_with(HashSet::new);
        seen.extend(red.iter().map(|i| print(i)));
        let changed = a != self.list || alerts != self.alerts;
        self.list = a;
        self.alerts = alerts;
        changed
    }
}

/// What is wrong now, stack by stack, then the machine's (off the UI thread: a crash's port is looked up with lsof).
/// What the machine adds: its parts, the loader's words for each running stack whose doze.hcl does not load (by
/// folder), and what stacks left behind.
#[derive(Debug, Clone, Default)]
pub(crate) struct Machine {
    pub(crate) parts: Vec<MachinePart>,
    pub(crate) broken: HashMap<String, String>,
    /// The folders whose doze.hcl was saved a moment ago and is being read again.
    pub(crate) checking: HashSet<String>,
    /// What stacks left behind, counted as Settings › Machine lists them: what Clean up clears, and the data
    /// folders (deleted one at a time, after asking).
    pub(crate) left: (usize, usize),
    /// This app can ask for the administrator's password, so a part not in place offers Set up (Repair).
    pub(crate) repairable: bool,
    /// The containers engine's items (broken, then worth doing), in the same words a stack's get.
    pub(crate) containers: Vec<Item>,
}

/// The containers engine's items as the hub has it now: what is broken, what is worth doing, and where `docker`
/// points when the window has looked (`docker`; with no window nobody has, and the item waits for one). Needs you
/// takes them from here with a window and without, so a container that keeps exiting is said in the menu bar
/// whether or not a window is open.
pub(crate) fn engine_items(
    hub: &doze_desk::Hub,
    docker: Option<&doze_containers_view::docker::Docker>,
) -> Vec<Item> {
    let engine = hub.engine();
    let mut items = doze_desk::containers::items(&engine, hub.now_ms());
    // As the status line: with no engine answering there is nothing to point docker at.
    let docker = docker.filter(|_| engine.engine.is_some());
    items.extend(docker.and_then(doze_desk::containers::docker_item));
    items
}

pub(crate) fn items_now(
    stacks: &[StackView],
    left: &HashMap<String, Left>,
    m: &Machine,
    now: SystemTime,
) -> Vec<Item> {
    let mut out = Vec::new();
    let nothing = Left::default();
    for st in stacks {
        let left = left
            .get(&*st.key.dir().to_string_lossy())
            .unwrap_or(&nothing);
        // The newest of the config's files.
        let last = st.folder.stamp;
        let mtime = last.map(|s| s.saved);
        // A running stack's doze.hcl that does not load is the item; "changed" only when it loads (Go).
        let config = m
            .broken
            .get(&st.dir)
            .filter(|_| st.running)
            .map(|err| doze_desk::overview::config_error(st, err, mtime, now));
        let changed = last
            .and_then(|s| doze_desk::overview::config_changed(s.what, s.saved, st.read_at(), now))
            .filter(|_| config.is_none() && !m.checking.contains(&st.dir));
        let f = StackFacts {
            failed: left.failed.as_ref(),
            without: &left.without,
            config: config.as_ref(),
            missing: st.folder.missing,
            changed: changed.as_ref(),
            changed_at: mtime,
        };
        out.extend(attention::stack_items(st, &f, now));
    }
    // Repair asks for the administrator's password through the system's prompt where it can (Settings › Machine's
    // Repair); elsewhere a part offers its command to copy.
    out.extend(attention::machine_items(
        &m.parts,
        m.repairable,
        m.left.0,
        m.left.1,
    ));
    out.extend(m.containers.iter().cloned());
    out
}

/// Whether `screen` says what `it` does: Home leads with every item, each page of a stack has what is wrong with the
/// stack in a banner, and a service's page or a container's (`open`) has its own trouble at its head.
fn said_by(screen: &Screen, open: Option<&str>, it: &Item) -> bool {
    let its_stack = |k: &doze_desk::StackKey| *k.dir().to_string_lossy() == *it.key;
    match screen {
        Screen::Library => true,
        Screen::Instance(k, name) => {
            its_stack(k) && (it.instance.is_empty() || it.instance == *name)
        }
        Screen::Stack(k) => its_stack(k) && it.instance.is_empty(),
        Screen::Containers => {
            it.key == doze_desk::containers::KEY
                && (it.instance.is_empty() || open == Some(it.instance.as_str()))
        }
        _ => false,
    }
}

impl Root {
    /// Builds Needs you again (once at a time; a move during a build builds once more after it), its words as the
    /// window is looked at (`clock`).
    pub(crate) fn rebuild_attention(&mut self, cx: &mut Context<Self>) {
        self.timed(cx, Self::build_attention);
    }

    fn build_attention(&mut self, cx: &mut Context<Self>) {
        if self.attn.building {
            self.attn.dirty = true;
            return;
        }
        self.attn.building = true;
        self.acts.update(cx, |a, cx| a.forget_stopped(cx));
        self.attn.acting = self.acts.read(cx).now();
        let said = self.attn.acting.1.clone();
        let stacks = self.hub.stacks();
        let now = self.hub.now();
        let home = self.hub.home().to_path_buf();
        let looked = self.hub.has_looked();
        let (doctor, broken, left) = self.attn.facts.update(cx, |f, cx| {
            // A running stack's doze.hcl is read again when saved (the CLI's word on it, as the page has it).
            let broken: HashMap<String, String> = stacks
                .iter()
                .filter(|s| s.running)
                .filter_map(|s| Some((s.dir.clone(), f.shape(s, cx)?.error?)))
                .collect();
            let checking = stacks
                .iter()
                .filter(|s| f.checking(&s.dir))
                .map(|s| s.dir.clone())
                .collect();
            (
                f.doctor(&stacks, cx),
                (broken, checking),
                f.leftovers(&home, looked.then_some(&stacks[..]), false, cx)
                    .map(|l| doze_desk::settings::leftovers::counts(&l))
                    .unwrap_or_default(),
            )
        });
        let (broken, checking) = broken;
        self.tell_broken(&broken, now, cx);
        let parts: Vec<MachinePart> = match self.attn.parts.clone() {
            Some(p) => p,
            None => doctor
                .map(|d| doze_desk::settings::machine::attention_parts(&d))
                .unwrap_or_default(),
        };
        self.attn.machine.clone_from(&parts);
        let machine = Machine {
            parts,
            broken,
            checking,
            left,
            repairable: doze_os::privilege::admin_supported(),
            containers: engine_items(&self.hub, self.status.docker.as_ref()),
        };
        self.build_items(stacks, said, machine, now, cx);
    }

    /// Needs you's items, off the UI thread, in the grain the window reads in (`clock`): glanced at, to the minute,
    /// with the wake for when its first word to the minute changes.
    fn build_items(
        &mut self,
        stacks: Vec<StackView>,
        left: HashMap<String, Left>,
        machine: Machine,
        now: SystemTime,
        cx: &mut Context<Self>,
    ) {
        let coarse = doze_display::is_coarse();
        let job = cx.background_executor().aside(move || {
            let (items, next) = if coarse {
                doze_display::coarse(|| items_now(&stacks, &left, &machine, now))
            } else {
                (items_now(&stacks, &left, &machine, now), None)
            };
            (items, next, stacks)
        });
        cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            let (items, next, stacks) = job.await;
            let _ = this.update(cx, |r, cx| {
                r.arm_next(next, cx);
                r.took_attention(items, &stacks, now, cx);
            });
        })
        .detach();
    }

    /// No alert over the page that says it itself; the bell keeps the item.
    pub(super) fn no_alert_here(&mut self, cx: &Context<Self>) {
        let open = self.containers.read(cx).open.as_deref();
        let screen = &self.screen;
        self.attn.alerts.retain(|it| !said_by(screen, open, it));
    }

    fn took_attention(
        &mut self,
        items: Vec<Item>,
        stacks: &[StackView],
        now: SystemTime,
        cx: &mut Context<Self>,
    ) {
        self.attn.building = false;
        // The menu bar's own list steps with the same items, so it is steady when the window closes.
        let raw = items.clone();
        let a = self.attn.steady.step(
            items,
            stacks,
            &|k| self.attn.acting.0.contains(k),
            &self.attn.not_now,
            now,
        );
        let bell_open = self.bell_open();
        let changed = self.attn.take(a, bell_open);
        let before = self.attn.alerts.len();
        self.no_alert_here(cx);
        // The menu bar and the notifications read the window's list while it is open.
        let busy = self.attn.acting.0.clone();
        crate::around::window_list(&self.attn.list, raw, stacks, &busy, now, cx);
        if changed || self.attn.alerts.len() != before {
            self.bell_follow(cx);
            self.feed_home(cx);
            cx.notify();
        }
        if let Some(since) = self.attn.away_since.filter(|_| !stacks.is_empty()) {
            self.attn.away_since = None;
            self.attn.away = attention::away::away_of(stacks, since, now, crate::instance::zone());
            cx.notify();
        }
        if self.attn.dirty {
            self.attn.dirty = false;
            self.rebuild_attention(cx);
        } else if self.attn.steady.waiting() && !self.attn.timer {
            self.attn.timer = true;
            cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
                cx.background_executor().timer(LOOK_AGAIN).await;
                let _ = this.update(cx, |r, cx| {
                    r.attn.timer = false;
                    r.rebuild_attention(cx);
                });
            })
            .detach();
        }
    }

    /// Acting moved: Needs you is built again only when a stack began or ended an action, or what one left to say came or went
    /// (a toast alone changes nothing here).
    pub(crate) fn acting_moved(&mut self, cx: &mut Context<Self>) {
        if self.acts.read(cx).now() != self.attn.acting {
            self.refresh_tabs(cx);
            self.rebuild_attention(cx);
        }
    }
}
