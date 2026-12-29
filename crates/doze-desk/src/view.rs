//! One stack as a page sees it.

use crate::conn::Link;
use crate::console::ConsoleView;
use crate::events::Journal;
use crate::series::Series;
use doze_control::InstanceView;
use doze_projects::StackKey;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// One stack (Go `hub.StackView`). Running stacks come from their daemon; stopped ones from the project record doze
/// wrote when they were up. The heavy parts are shared, so taking a view is cheap; comparing two says whether a
/// page must redraw.
#[derive(Debug, Clone, PartialEq)]
pub struct StackView {
    /// Identifies the stack across refreshes: its state folder.
    pub key: StackKey,
    /// The stack's name.
    pub name: String,
    /// The folder its doze.hcl is in.
    pub dir: String,
    /// That folder as last read, when the hub gave this view.
    pub folder: Arc<crate::OnDisk>,
    /// Of doze's own daemon for the shared containers: the folder of each project that uses one, as last read.
    pub folders: Vec<(String, Arc<crate::OnDisk>)>,
    /// How long a service sits idle before it sleeps.
    pub idle_timeout: Duration,
    /// A daemon holds the control socket.
    pub running: bool,
    /// The connection to a running daemon.
    pub link: Link,
    /// A page watches this stack's meters, so a frame is due every second and silence means something.
    pub metered: bool,
    /// When the daemon read doze.hcl; `None` from an older daemon.
    pub loaded: Option<SystemTime>,
    /// When it read the file again without a restart (a block's `url` edited); `None` when it has not.
    pub reread: Option<SystemTime>,
    /// The stack as last seen, in name order.
    pub instances: Arc<Vec<InstanceView>>,
    /// The journal kept, oldest first.
    pub events: Arc<Journal>,
    /// Each instance's meters over time, while a page watches stats.
    pub series: Arc<BTreeMap<String, Series>>,
    /// The module consoles pages are showing, by instance.
    pub consoles: Arc<BTreeMap<String, ConsoleView>>,
    /// How many log lines were ever added (the logs page's version); the lines are read with [`crate::Hub::logs`].
    pub logs_added: u64,
    /// From the project record, for a stopped stack.
    pub last_up: Option<SystemTime>,
    pub last_down: Option<SystemTime>,
    /// The computer's restart ended it, not a crash of its own.
    pub ended_by_restart: bool,
    /// Why it did not come back by itself after that restart, though it was to; empty otherwise.
    pub not_back: String,
    /// What `doze up` started last time, from the project record; empty means everything.
    pub last_set: Vec<String>,
    /// When this stack's daemon started (when it read doze.hcl), or when the hub first saw it: "up 14m".
    pub since: Option<SystemTime>,
    /// This app has an action in flight on the stack (up, down, restart, a wake that starts it; [`crate::Hub::set_acting`]):
    /// its daemon starting or exiting under it is the action's own doing, not a daemon that stopped answering.
    pub acting: bool,
    /// It is not up, and its last stop did not end well: something of it may still run ([`crate::Hub::set_still_runs`]).
    /// What is known of each block then.
    pub still_runs: Option<std::sync::Arc<crate::still_runs::StillRuns>>,
    /// The doze its daemon runs, as the daemon said in its hello on the last connect (an empty version: a daemon that
    /// predates saying it). `None` until a connect has said, and for a stopped stack.
    pub daemon: Option<doze_control::Build>,
}

impl StackView {
    /// When the daemon last read doze.hcl: an edit saved since is one it does not run.
    #[must_use]
    pub fn read_at(&self) -> Option<SystemTime> {
        self.reread.or(self.loaded)
    }

    /// A stack with nothing known yet but its key.
    pub fn new(key: StackKey) -> StackView {
        StackView {
            key,
            name: String::new(),
            dir: String::new(),
            folder: Arc::default(),
            folders: Vec::new(),
            idle_timeout: Duration::ZERO,
            running: false,
            link: Link::default(),
            metered: false,
            loaded: None,
            reread: None,
            instances: Arc::default(),
            events: Arc::default(),
            series: Arc::default(),
            consoles: Arc::default(),
            logs_added: 0,
            last_up: None,
            last_down: None,
            ended_by_restart: false,
            not_back: String::new(),
            last_set: Vec::new(),
            since: None,
            acting: false,
            still_runs: None,
            daemon: None,
        }
    }

    /// The stack runs and its daemon is not answering: down for [`crate::LOST_AFTER`], with no action of this app on
    /// it. What Needs you, the Library's pill, the frozen rows and the menu bar all go by.
    pub fn daemon_lost(&self, now: SystemTime) -> bool {
        self.running && !self.acting && self.link.lost(now)
    }

    /// Its daemon has been lost for so long that ending it is offered.
    pub fn may_be_ended(&self, now: SystemTime) -> bool {
        self.daemon_lost(now) && self.link.lost_for(now, crate::OFFER_AFTER)
    }

    /// The connection as the pages say it: a drop that is not (yet) [`StackView::daemon_lost`] is connecting.
    pub fn conn_shown(&self, now: SystemTime) -> crate::Conn {
        match self.link.shown(now) {
            crate::Conn::Down if !self.daemon_lost(now) => crate::Conn::Connecting,
            c => c,
        }
    }

    /// Every service of a running, answering stack is asleep: it is up, and the next connection wakes what it needs.
    /// Tasks, and services turned off or paused, do not count either way.
    pub fn all_asleep(&self) -> bool {
        use doze_display::{Look, look};
        if !self.running || !self.link.is_live() {
            return false;
        }
        let snap = self.words();
        let mut asleep = 0;
        for i in snap.instances.iter().filter(|i| i.counts()) {
            match look(i) {
                Look::Asleep => asleep += 1,
                Look::Off | Look::Paused => {}
                _ => return false,
            }
        }
        asleep > 0
    }

    /// The instance named `name`.
    pub fn instance(&self, name: &str) -> Option<&InstanceView> {
        self.instances.iter().find(|v| v.name == name)
    }

    /// The stack as the words read it at `now`: of one whose daemon does not answer, how it was.
    pub fn words_at(&self, now: SystemTime) -> doze_display::Snapshot {
        let mut snap = self.words();
        if self.daemon_lost(now) {
            for v in &mut snap.instances {
                v.last_word = true;
            }
        }
        snap
    }

    /// The stack as the words read it.
    pub fn words(&self) -> doze_display::Snapshot {
        crate::convert::snapshot(self.idle_timeout, &self.instances)
    }
}

/// What a stack that is up with every service asleep reads ([`StackView::all_asleep`]): not running, not stopped.
pub const ALL_ASLEEP: &str = "asleep · wakes on use";
