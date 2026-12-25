//! What one running stack's daemon has said, folded as the Go hub's `apply` folded it. Each fold says which parts
//! of the stack it changed.

use crate::changed::Parts;
use crate::console::{ConsoleView, Rates};
use crate::convert;
use crate::ring::LogRing;
use crate::view::StackView;
use doze_control::{Build, ConsoleFrame, FollowEvent, Frame, InstanceView, Snapshot, Topic};
use doze_projects::StackKey;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Instant, SystemTime};

/// One running stack's state: the view pages read, and the log ring and the console rates behind it.
#[derive(Debug)]
pub(crate) struct StackState {
    pub(crate) view: StackView,
    pub(crate) ring: LogRing,
    rates: HashMap<String, Rates>,
    /// The tables a console's new subscription will replay, by instance (see [`ConsoleView::apply`]).
    replays: HashMap<String, Vec<String>>,
    /// When the hub first saw the daemon.
    first_seen: SystemTime,
    /// The connection was lost and is back since the hub last looked: whoever answers now, it is the daemon of now.
    pub(crate) back: bool,
}

impl StackState {
    pub(crate) fn new(key: StackKey, now: SystemTime) -> StackState {
        let mut view = StackView::new(key);
        view.running = true;
        view.since = Some(now);
        StackState {
            view,
            ring: LogRing::new(),
            rates: HashMap::new(),
            replays: HashMap::new(),
            first_seen: now,
            back: false,
        }
    }

    /// What the daemon said the stack is, after each connect: its name, folder, idle time and when it read
    /// doze.hcl. The instances come from the subscription's own snapshot, which follows it.
    pub(crate) fn snapshot(&mut self, s: &Snapshot, daemon: Option<&Build>) -> Parts {
        let v = &mut self.view;
        let before = (
            v.name.clone(),
            v.dir.clone(),
            v.idle_timeout,
            (v.loaded, v.reread),
            v.daemon.clone(),
        );
        v.daemon = Some(daemon.cloned().unwrap_or_default());
        v.name.clone_from(&s.stack);
        v.dir.clone_from(&s.dir);
        v.idle_timeout = s.idle_timeout.to_std();
        v.loaded = convert::time(&s.loaded);
        v.reread = convert::time(&s.reread);
        // The daemon read doze.hcl when it started, which may be long before the hub saw it: "up" counts from then.
        v.since = Some(match v.loaded {
            Some(l) if l < self.first_seen => l,
            _ => self.first_seen,
        });
        if before
            == (
                v.name.clone(),
                v.dir.clone(),
                v.idle_timeout,
                (v.loaded, v.reread),
                v.daemon.clone(),
            )
        {
            Parts::NONE
        } else {
            Parts::META
        }
    }

    /// What the follower said about its connection.
    pub(crate) fn link(&mut self, e: &FollowEvent, now: SystemTime) -> Parts {
        let down = self.view.link.conn == crate::Conn::Down;
        self.back |= down && matches!(e, FollowEvent::Live);
        if self.view.link.on(e, now) {
            Parts::CONN
        } else {
            Parts::NONE
        }
    }

    /// Folds a topic frame in.
    pub(crate) fn apply(&mut self, f: &Frame, now: SystemTime) -> Parts {
        let was_live = self.view.link.is_live();
        self.view.link.frame(now);
        let conn = if was_live { Parts::NONE } else { Parts::CONN };
        conn | match f.known_topic() {
            Some(Topic::Instances) => self.instances(f),
            Some(Topic::Stats) => self.stats(f),
            Some(Topic::Journal) => self.journal(f),
            Some(Topic::Logs) => self.log(f),
            Some(Topic::Console) | None => Parts::NONE,
        }
    }

    fn instances(&mut self, f: &Frame) -> Parts {
        let list = Arc::make_mut(&mut self.view.instances);
        if f.snapshot {
            let old = std::mem::take(list);
            list.extend(f.instances.iter().map(|v| {
                let mut n = v.clone();
                keep_meters(&mut n, old.iter().find(|o| o.name == v.name));
                n
            }));
            list.sort_by(|a, b| a.name.cmp(&b.name));
        } else {
            for v in &f.instances {
                match list.iter_mut().find(|x| x.name == v.name) {
                    Some(slot) => {
                        let (ram, cpu, pid) = (slot.ram, slot.cpu, slot.pid);
                        slot.clone_from(v);
                        keep(slot, ram, cpu, pid);
                    }
                    None => {
                        list.push(v.clone());
                        list.sort_by(|a, b| a.name.cmp(&b.name));
                    }
                }
            }
        }
        list.retain(|v| !f.removed.contains(&v.name));
        match convert::time(&f.reread) {
            None => Parts::INSTANCES,
            at => {
                self.view.reread = at;
                Parts::INSTANCES | Parts::META
            }
        }
    }

    fn stats(&mut self, f: &Frame) -> Parts {
        let at = convert::time(&f.at);
        let mut parts = Parts::NONE;
        for st in &f.stats {
            if Arc::make_mut(&mut self.view.series)
                .entry(st.name.clone())
                .or_default()
                .push(st, at)
            {
                parts |= Parts::STATS;
            }
            if let Some(row) = row_of(&mut self.view.instances, &st.name, st) {
                row.ram = st.ram;
                row.cpu = st.cpu;
                row.conns = st.conns;
                parts |= Parts::STATS;
            }
        }
        parts
    }

    fn journal(&mut self, f: &Frame) -> Parts {
        match &f.event {
            Some(e) if Arc::make_mut(&mut self.view.events).add(e) => Parts::JOURNAL,
            _ => Parts::NONE,
        }
    }

    fn log(&mut self, f: &Frame) -> Parts {
        match &f.log {
            Some(l) if self.ring.push(l) => {
                self.view.logs_added = self.ring.added("");
                Parts::LOGS
            }
            _ => Parts::NONE,
        }
    }

    /// A page watches the meters, or no page does.
    pub(crate) fn set_metered(&mut self, metered: bool) -> Parts {
        if self.view.metered == metered {
            return Parts::NONE;
        }
        self.view.metered = metered;
        Parts::CONN
    }

    /// What the project record says was started last time.
    pub(crate) fn set_record(&mut self, last_set: &[String]) -> Parts {
        if self.view.last_set == last_set {
            return Parts::NONE;
        }
        self.view.last_set = last_set.to_vec();
        Parts::META
    }

    /// A console starts being shown (an empty one until its spec arrives), or stops (forgetting its rows).
    pub(crate) fn set_console(&mut self, inst: &str, shown: bool) -> Parts {
        let consoles = &self.view.consoles;
        if consoles.contains_key(inst) == shown {
            return Parts::NONE;
        }
        let consoles = Arc::make_mut(&mut self.view.consoles);
        if shown {
            consoles.insert(inst.to_owned(), ConsoleView::default());
        } else {
            consoles.remove(inst);
            self.rates.remove(inst);
            self.replays.remove(inst);
        }
        Parts::CONSOLE
    }

    /// A console's frame.
    pub(crate) fn console(&mut self, inst: &str, f: &ConsoleFrame, now: Instant) -> Parts {
        if !self.view.consoles.contains_key(inst) {
            return Parts::NONE;
        }
        let replay = !f.rows.is_empty()
            && self.replays.get_mut(inst).is_some_and(|p| {
                let had = p.contains(&f.panel);
                p.retain(|x| x != &f.panel);
                had
            });
        let rates = self.rates.entry(inst.to_owned()).or_default();
        let changed = Arc::make_mut(&mut self.view.consoles)
            .get_mut(inst)
            .is_some_and(|c| c.apply(rates, f, now, replay));
        if changed { Parts::CONSOLE } else { Parts::NONE }
    }

    /// A console's subscription failed.
    pub(crate) fn console_failed(&mut self, inst: &str, error: &str) -> Parts {
        if !self.view.consoles.contains_key(inst) {
            return Parts::NONE;
        }
        let changed = Arc::make_mut(&mut self.view.consoles)
            .get_mut(inst)
            .is_some_and(|c| c.failed(error));
        if changed { Parts::CONSOLE } else { Parts::NONE }
    }

    /// The console follows another stream: that panel's rows start again, and the new subscription replays the
    /// tables held.
    pub(crate) fn refollow(&mut self, inst: &str, panel: &str) -> Parts {
        if let Some(c) = self.view.consoles.get(inst) {
            self.replays
                .insert(inst.to_owned(), c.tables.keys().cloned().collect());
        }
        let held = self
            .view
            .consoles
            .get(inst)
            .is_some_and(|c| c.streams.contains_key(panel));
        if !held {
            return Parts::NONE;
        }
        if let Some(c) = Arc::make_mut(&mut self.view.consoles).get_mut(inst) {
            c.streams.remove(panel);
        }
        Parts::CONSOLE
    }
}

/// The Rust daemon's `instances` topic carries no meters (they come on `stats`, and only while a page watches them),
/// so a row it sends would read 0 MB and 0% until the next reading, and keep reading so on a page that does not watch:
/// the tiles and the sidebar showed 0 while the instance page's graph showed 12 MB. A row that says nothing of its
/// meters keeps the last ones read for the same process.
fn keep_meters(new: &mut InstanceView, old: Option<&InstanceView>) {
    if let Some(o) = old {
        keep(new, o.ram, o.cpu, o.pid);
    }
}

fn keep(new: &mut InstanceView, ram: i64, cpu: f64, pid: i64) {
    if new.ram == 0 && new.cpu <= 0.0 && new.pid != 0 && new.pid == pid {
        new.ram = ram;
        new.cpu = cpu;
    }
}

/// The row of the instance a reading is for, if its meters differ from the reading's.
fn row_of<'a>(
    list: &'a mut Arc<Vec<InstanceView>>,
    name: &str,
    st: &doze_control::StatView,
) -> Option<&'a mut InstanceView> {
    let differs = list
        .iter()
        .any(|v| v.name == name && (v.ram != st.ram || v.cpu != st.cpu || v.conns != st.conns));
    if !differs {
        return None;
    }
    Arc::make_mut(list).iter_mut().find(|v| v.name == name)
}

#[cfg(test)]
mod tests {
    use super::{Parts, StackState};
    use doze_control::{Frame, InstanceView, Snapshot, StatView, Topic};
    use doze_projects::StackKey;
    use std::time::SystemTime;

    fn row(name: &str, pid: i64) -> InstanceView {
        InstanceView {
            name: name.into(),
            state: "running".into(),
            pid,
            ..InstanceView::default()
        }
    }

    fn instances(snapshot: bool, rows: Vec<InstanceView>) -> Frame {
        Frame {
            topic: Topic::Instances.as_str().into(),
            snapshot,
            instances: rows,
            ..Frame::default()
        }
    }

    fn meters(st: &StackState, name: &str) -> (i64, f64) {
        let v = st.view.instances.iter().find(|v| v.name == name);
        v.map_or((-1, -1.0), |v| (v.ram, v.cpu))
    }

    #[test]
    fn a_row_without_meters_keeps_the_last_reading_of_its_process() {
        let now = SystemTime::now();
        let mut st = StackState::new(StackKey::new("/x/shop"), now);
        st.apply(&instances(true, vec![row("db", 7), row("api", 8)]), now);
        let stats = Frame {
            topic: Topic::Stats.as_str().into(),
            stats: vec![StatView {
                name: "db".into(),
                pid: 7,
                ram: 12 << 20,
                cpu: 1.5,
                ..StatView::default()
            }],
            ..Frame::default()
        };
        st.apply(&stats, now);
        assert_eq!(meters(&st, "db"), (12 << 20, 1.5));

        // A change of state or connections, with no meters: the reading stays.
        let mut conns = row("db", 7);
        conns.conns = 2;
        st.apply(&instances(false, vec![conns]), now);
        assert_eq!(meters(&st, "db"), (12 << 20, 1.5));
        // A snapshot (a new subscription when a page starts watching) keeps it too.
        st.apply(&instances(true, vec![row("db", 7), row("api", 8)]), now);
        assert_eq!(meters(&st, "db"), (12 << 20, 1.5));
        // A row that carries meters is taken whole (an idle process reads 0%).
        let mut said = row("db", 7);
        said.ram = 3 << 20;
        st.apply(&instances(false, vec![said]), now);
        assert_eq!(meters(&st, "db"), (3 << 20, 0.0));
        // Another process, or none (asleep): the old reading is not its own.
        st.apply(&instances(false, vec![row("db", 9)]), now);
        assert_eq!(meters(&st, "db"), (0, 0.0));
        st.apply(&stats, now);
        st.apply(&instances(true, vec![row("db", 0)]), now);
        assert_eq!(meters(&st, "db"), (0, 0.0));
    }

    /// A `url` edited and read again: the row says the new one and the file is no longer newer than the stack, while
    /// "up since" stays the daemon's start.
    #[test]
    fn a_file_read_again_without_a_restart_moves_when_it_was_read_and_not_since_when_it_is_up() {
        let at = |s: u64| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s);
        let stamp = doze_control::Timestamp::from_system_time;
        let mut st = StackState::new(StackKey::new("/x/shop"), at(200));
        let mut said = Snapshot {
            loaded: stamp(at(100)),
            ..Snapshot::default()
        };
        st.snapshot(&said, None);
        assert_eq!(
            (st.view.read_at(), st.view.since),
            (Some(at(100)), Some(at(100)))
        );
        let mut db = row("db", 7);
        db.url = "postgres://db.shop.doze:5432/b".into();
        let f = Frame {
            reread: stamp(at(300)),
            ..instances(false, vec![db])
        };
        assert_eq!(
            st.apply(&f, at(300)),
            Parts::CONN | Parts::INSTANCES | Parts::META
        );
        assert_eq!(st.view.instances[0].url, "postgres://db.shop.doze:5432/b");
        assert_eq!(
            (st.view.read_at(), st.view.since),
            (Some(at(300)), Some(at(100)))
        );
        // A frame that says nothing of it changes nothing; a reconnect says it again.
        st.apply(&instances(false, vec![row("db", 7)]), at(301));
        assert_eq!(st.view.read_at(), Some(at(300)));
        said.reread = stamp(at(300));
        st.snapshot(&said, None);
        assert_eq!(
            (st.view.read_at(), st.view.since),
            (Some(at(300)), Some(at(100)))
        );
        // Another daemon, started after: its own start is its last read.
        said.reread = doze_control::Timestamp::zero();
        st.snapshot(&said, None);
        assert_eq!(st.view.read_at(), Some(at(100)));
    }
}
