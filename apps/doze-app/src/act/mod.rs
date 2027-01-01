//! Acting: one place every page asks to do something. A verb on a service asks first
//! when doze-desk says to ([`doze_desk::act::dialog_of`]), else goes to the daemon on its own connection; a stack's
//! action goes to the CLI after the checks before Up; a module's action asks for its input; a folder with no doze.hcl
//! is set up the way chosen. Everything runs off the UI thread; while it runs the stack or the service is busy, and
//! what it ends with is said (a toast, kept among the recent lines) or, for a stack, kept on its page.
//!
//! `Acts` is one entity for the app (a gpui global), so a page asks it and the window draws what it raises: a dialog,
//! the checks' sheet, the start sheet. It outlives the window, so recent lines survive a close.

mod check;
mod cut;
mod left;
mod run;
mod shared;

use crate::aside::Aside as _;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use doze_desk::act::{
    Busy, Cli, Dialog, Failure, Halt, Left, Notices, Preflight, StackAction, StartSheet,
    first_start,
};
use doze_desk::{Hub, StackKey};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, Task};

pub(crate) use check::Then;
#[cfg(feature = "capture")]
pub(crate) use cut::LONG_STOP;

/// What a dialog's buttons act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ask {
    /// The stack (none for setting a folder up).
    pub(crate) key: Option<StackKey>,
    pub(crate) dialog: Dialog,
}

/// The checks' sheet, and what goes ahead when it is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Check {
    pub(crate) key: StackKey,
    pub(crate) found: Preflight,
    pub(crate) then: Then,
    /// The ports the start declares (a stop is checked against them again).
    pub(crate) ports: Vec<u16>,
    /// What was asked to start, by name (for "Up without").
    pub(crate) names: Vec<String>,
}

/// What the window is asked to show.
#[derive(Debug, Clone)]
pub(crate) enum ActsEvent {
    Ask(Ask),
    Check(Check),
    Start(StackKey, StartSheet),
    /// A folder was set up: show its stack.
    Open(PathBuf),
    /// The machine's setup asked for (a preflight's Set up): the run sheet.
    Repair,
    /// A module's action with a form: its fields over the page (the stack, the instance, the action).
    Form(StackKey, String, doze_desk::page::console::Action),
}

/// The app's acting.
pub(crate) struct Acts {
    pub(crate) hub: Hub,
    /// The doze CLI for stack actions; `None` when no doze is found.
    pub(crate) cli: Option<Cli>,
    /// Where stopped stacks' shapes come from.
    pub(crate) mode: crate::facts::Mode,
    pub(crate) notices: Notices,
    /// The stacks with an action in flight.
    pub(crate) busy: HashMap<StackKey, Busy>,
    /// When each stack's action began, and the services it was asked to start by name (a stopped stack's row
    /// switched on): what the busy state is drawn on, once it has lasted [`SHOW_BUSY_AFTER`].
    pub(crate) begun: HashMap<StackKey, (Instant, Vec<String>)>,
    /// The hand on each action in flight, to end it, and what the person asked instead ([`cut`]).
    halts: HashMap<StackKey, Halt>,
    instead: HashMap<StackKey, StackAction>,
    /// The last stack action that did not work, by stack, until dismissed.
    pub(crate) failed: HashMap<StackKey, Failure>,
    /// The data each stack's containers start without since its last up from here, until put away or up again.
    pub(crate) without: HashMap<StackKey, Vec<String>>,
    /// The looks at what stops left running ([`left`]).
    looks: HashMap<StackKey, Task<()>>,
    /// Services with a verb in flight.
    pub(crate) doing: HashMap<(StackKey, String), doze_control::Verb>,
    /// The Recent popover is open.
    pub(crate) recent: bool,
    /// A folder being set up, and the way (`init`, `empty`).
    pub(crate) writing: Option<(PathBuf, String)>,
    expiry: Option<Task<()>>,
}

/// The stacks mid-action, and what the last action of each left to say ([`Acts::now`]).
pub(crate) type Acting = (BTreeSet<String>, HashMap<String, Left>);

impl EventEmitter<ActsEvent> for Acts {}

/// How long an action runs before it is shown as running: under it, the page does not change at all.
pub(crate) const SHOW_BUSY_AFTER: Duration = Duration::from_millis(150);

struct Handle(Entity<Acts>);

impl Global for Handle {}

/// The app's [`Acts`], once a window made it.
pub(crate) fn acts(cx: &App) -> Option<Entity<Acts>> {
    cx.try_global::<Handle>().map(|h| h.0.clone())
}

/// The app's [`Acts`], made on first use.
pub(crate) fn ensure(hub: &Hub, mode: &crate::facts::Mode, cx: &mut App) -> Entity<Acts> {
    if let Some(a) = acts(cx) {
        return a;
    }
    let cli = match mode {
        crate::facts::Mode::Live(doze) => doze.clone(),
        // The fixture puts a stand-in doze in its home (crate::fixture), so its stack actions run a real subprocess.
        crate::facts::Mode::Fixture => Some(hub.home().join("bin").join("doze")),
    }
    .map(|program| Cli {
        program,
        home: hub.home().to_path_buf(),
    });
    let a = cx.new(|_| Acts {
        hub: hub.clone(),
        cli,
        mode: mode.clone(),
        notices: Notices::default(),
        busy: HashMap::new(),
        begun: HashMap::new(),
        halts: HashMap::new(),
        instead: HashMap::new(),
        failed: HashMap::new(),
        without: HashMap::new(),
        looks: HashMap::new(),
        doing: HashMap::new(),
        recent: false,
        writing: None,
        expiry: None,
    });
    cx.set_global(Handle(a.clone()));
    a
}

impl Acts {
    /// Says `text`: a toast now, and a line kept.
    pub(crate) fn say(&mut self, text: impl Into<String>, bad: bool, cx: &mut Context<Self>) {
        self.say_id(text, bad, cx);
    }

    /// [`Acts::say`], returning the toast's id (to take it away when what it says is over).
    pub(crate) fn say_id(
        &mut self,
        text: impl Into<String>,
        bad: bool,
        cx: &mut Context<Self>,
    ) -> u64 {
        let text = text.into();
        #[cfg(feature = "fixtures")]
        crate::driver::toast(&text);
        let id = self
            .notices
            .say(text, bad, SystemTime::now(), Instant::now());
        self.schedule(cx);
        cx.notify();
        id
    }

    /// [`Acts::say_id`], of something that is under way.
    pub(crate) fn say_going(&mut self, text: impl Into<String>, cx: &mut Context<Self>) -> u64 {
        let text = text.into();
        #[cfg(feature = "fixtures")]
        crate::driver::toast(&text);
        let id = (self.notices).say_going(text, SystemTime::now(), Instant::now());
        self.schedule(cx);
        cx.notify();
        id
    }

    /// Takes a toast away.
    pub(crate) fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        self.notices.dismiss(id);
        self.schedule(cx);
        cx.notify();
    }

    /// Opens or closes the Recent popover.
    pub(crate) fn toggle_recent(&mut self, cx: &mut Context<Self>) {
        self.recent = !self.recent;
        cx.notify();
    }

    /// Wakes once, when the next toast's time is up: no timer runs while no toast shows.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        let Some(wait) = self.notices.next_expiry(Instant::now()) else {
            self.expiry = None;
            return;
        };
        self.expiry = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |a, cx| {
                a.notices.expire(Instant::now());
                a.schedule(cx);
                cx.notify();
            });
        }));
    }

    /// What the stack is busy doing, if anything.
    pub(crate) fn busy_of(&self, key: &StackKey) -> Option<Busy> {
        self.busy.get(key).copied()
    }

    /// What the stack is busy doing, once it has been for [`SHOW_BUSY_AFTER`]: what the words and the spinners say, so
    /// an action over at once never blinks. (The switch moves at once, and stays off while busy: [`Acts::busy_of`].)
    pub(crate) fn busy_shown(&self, key: &StackKey) -> Option<Busy> {
        let b = self.busy_of(key)?;
        let (at, _) = self.begun.get(key)?;
        (at.elapsed() >= SHOW_BUSY_AFTER).then_some(b)
    }

    /// The services a stack's action in flight was asked to start by name, once it shows ([`Acts::busy_shown`]).
    pub(crate) fn touched(&self, key: &StackKey) -> &[String] {
        match (self.busy_shown(key), self.begun.get(key)) {
            (Some(_), Some((_, names))) => names,
            _ => &[],
        }
    }

    /// Every service of the stack is being put to sleep (Sleep everything, in flight).
    pub(crate) fn sleeping_all(&self, key: &StackKey) -> bool {
        self.doing.get(&(key.clone(), String::new())) == Some(&doze_control::Verb::Sleep)
    }

    /// Every service of the stack is being woken (Wake all, in flight).
    pub(crate) fn waking_all(&self, key: &StackKey) -> bool {
        self.doing.get(&(key.clone(), String::new())) == Some(&doze_control::Verb::Wake)
    }

    /// Wake everything (the button over the services' switches, once all are asleep): every service the config has not
    /// switched off, with what it needs (`doze wake` with no names). The way back from Sleep all: a connection wakes
    /// only what it reaches, and nothing connects to a service told never to sleep (a queue's consumer).
    pub(crate) fn wake_all(&mut self, key: &StackKey, cx: &mut Context<Self>) {
        let Some(st) = self.hub.stack(key) else {
            return;
        };
        if !st.running
            || self.busy_of(key).is_some()
            || self.doing.contains_key(&(key.clone(), String::new()))
        {
            return;
        }
        self.verb(key, "", doze_control::Verb::Wake, cx);
    }

    /// Sleep everything (the moon, its menu item, `s` with the stack selected): the daemon puts every service to sleep
    /// and stays up, so the next connection wakes what it needs (`doze sleep` with no names). Down stops the daemon.
    pub(crate) fn sleep_all(&mut self, key: &StackKey, cx: &mut Context<Self>) {
        let Some(st) = self.hub.stack(key) else {
            return;
        };
        if !st.running
            || self.busy_of(key).is_some()
            || self.doing.contains_key(&(key.clone(), String::new()))
        {
            return;
        }
        let all = [String::new()];
        let doing = first_start::Doing::Services(doze_control::Verb::Sleep, &all);
        let asks = first_start::question(&st, doing, &[]).is_some();
        self.verb(key, "", doze_control::Verb::Sleep, cx);
        if !asks && let Some(left) = doze_desk::shared::left_alone(&st) {
            self.say(left, false, cx);
        }
    }

    /// Puts a failed stack action away.
    pub(crate) fn dismiss_failure(&mut self, key: &StackKey, cx: &mut Context<Self>) {
        if self.failed.remove(key).is_some() {
            cx.notify();
        }
    }

    /// Puts away what a stack's containers start without.
    pub(crate) fn dismiss_without(&mut self, key: &StackKey, cx: &mut Context<Self>) {
        if self.without.remove(key).is_some() {
            cx.notify();
        }
    }

    /// The stacks mid-action, and what the last action of each left to say, by stack folder (Needs you's keys).
    pub(crate) fn now(&self) -> Acting {
        let dir = |k: &StackKey| k.dir().to_string_lossy().into_owned();
        let mut left: HashMap<String, Left> = HashMap::new();
        for (k, f) in &self.failed {
            left.entry(dir(k)).or_default().failed = Some(f.clone());
        }
        for (k, w) in &self.without {
            left.entry(dir(k)).or_default().without.clone_from(w);
        }
        (self.busy.keys().map(dir).collect(), left)
    }

    /// The start sheet for a stopped stack.
    pub(crate) fn choose_start(&mut self, key: &StackKey, cx: &mut Context<Self>) {
        let Some(st) = self.hub.stack(key) else {
            return;
        };
        if st.running {
            return;
        }
        let (mode, dir, name, last) = (
            self.mode.clone(),
            PathBuf::from(&st.dir),
            st.name.clone(),
            st.last_set.clone(),
        );
        let key = key.clone();
        cx.spawn(async move |this, cx| {
            let shape = cx
                .background_executor()
                .aside(move || check::shape_now(&mode, &dir))
                .await;
            let sheet = StartSheet::new(&name, &shape.decls, &last);
            let _ = this.update(cx, |_, cx| cx.emit(ActsEvent::Start(key, sheet)));
        })
        .detach();
    }

    /// A stack's action, as its switch, its menu or a key asks: the checks before Up, the question before Down or
    /// Remove, then the CLI.
    pub(crate) fn stack(&mut self, key: &StackKey, action: StackAction, cx: &mut Context<Self>) {
        let Some(st) = self.hub.stack(key) else {
            return;
        };
        if let Some(b) = self.busy_of(key)
            && !cut::cuts(&action, b)
        {
            self.say(format!("{} is already {}", st.name, b.word()), true, cx);
            return;
        }
        match action {
            StackAction::Remove => self.ask(Some(key), doze_desk::act::forget_dialog(&st), cx),
            StackAction::Down => {
                let d = doze_desk::act::stop_dialog(&st);
                if d.needed {
                    self.ask(Some(key), d, cx);
                } else {
                    self.run_stack(key, StackAction::Down, cx);
                }
            }
            StackAction::DownNow => {
                self.ask(Some(key), doze_desk::act::stop_now_dialog(&st), cx);
            }
            StackAction::Restart => self.restart_stack(key, cx),
            up => self.check_up(key, up, cx),
        }
    }

    fn ask(&mut self, key: Option<&StackKey>, dialog: Dialog, cx: &mut Context<Self>) {
        cx.emit(ActsEvent::Ask(Ask {
            key: key.cloned(),
            dialog,
        }));
    }
}
