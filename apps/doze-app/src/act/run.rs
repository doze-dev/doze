//! Running what was asked: a service's verb on the daemon (Go `Do`, `DoAll`), a stack's action through the CLI (Go
//! `Stack`), a module's action (Go `Admin`), a folder set up (Go `Setup`), and a dialog's button.

use std::path::{Path, PathBuf};

use doze_control::Verb;
use doze_desk::StackKey;
use doze_desk::act::first_start::{self, Doing};
use doze_desk::act::{Button, Failure, StackAction, dialog_of};
use doze_desk::still_runs::StillRuns;
use doze_display as words;
use gpui::Context;

use super::{Acts, ActsEvent, Ask};
use crate::aside::Aside as _;

/// What the app says when it has no doze to run.
const NO_DOZE: &str = "doze is not on this Mac's PATH, so the app cannot start or stop stacks. Install doze, then try again; from a terminal: doze up";

impl Acts {
    /// A verb on the service `name`, as its switch, its button or its key asks: the question first when doze-desk says
    /// one is due, the look before it wakes, then the daemon.
    pub(crate) fn verb(&mut self, key: &StackKey, name: &str, verb: Verb, cx: &mut Context<Self>) {
        let Some(st) = self.hub.stack(key) else {
            return;
        };
        if !st.link.is_live() {
            // Go's refusal: dialling would hang and then say something worse.
            self.say(
                format!(
                    "{} {name}: doze does not answer for this stack, so nothing was sent",
                    verb.as_str()
                ),
                true,
                cx,
            );
            return;
        }
        if self.hub.shared_key(key, name).is_some() {
            self.shared_verb(name, verb, cx);
            return;
        }
        if name.is_empty() {
            // The whole stack ("Sleep everything in shop"): the daemon takes no target as every one, as Go's `Do`.
            self.run_verbs(key, verb, vec![String::new()], cx);
            return;
        }
        let container = st
            .instances
            .iter()
            .any(|v| v.name == name && v.kind == "container");
        match verb {
            Verb::Reset if container => self.ask_reset(key, name, cx),
            Verb::Sleep | Verb::Restart | Verb::Reset | Verb::Off => {
                let d = dialog_of(&st, name, verb.as_str(), words::home().as_deref());
                if d.needed {
                    self.ask(Some(key), d, cx);
                } else {
                    self.run_verbs(key, verb, vec![name.to_owned()], cx);
                }
            }
            Verb::Wake | Verb::On => self.check_wake(key, name, verb, cx),
            _ => self.run_verbs(key, verb, vec![name.to_owned()], cx),
        }
    }

    /// Asks before a container's reset, once the daemon has said what it would delete and leave; when it would delete
    /// nothing (its volume mounted elsewhere, no engine, an older daemon) that is said and nothing is asked.
    fn ask_reset(&mut self, key: &StackKey, name: &str, cx: &mut Context<Self>) {
        let (hub, k, n) = (self.hub.clone(), key.clone(), name.to_owned());
        cx.spawn(async move |this, cx| {
            let (hub, at, on) = (hub.clone(), k.clone(), n.clone());
            let plan = cx
                .background_executor()
                .aside(move || hub.reset_plan(&at, &on))
                .await;
            let _ = this.update(cx, |a, cx| match plan {
                Ok(plan) => {
                    let home = words::home();
                    let d = doze_desk::act::reset_container_dialog(&n, &plan, home.as_deref());
                    a.ask(Some(&k), d, cx);
                }
                Err(e) => a.say(words::humanise(&e.to_string()).to_owned(), true, cx),
            });
        })
        .detach();
    }

    /// Runs `verb` on each of `targets` in order, stopping at the first failure ("Sleep db and api" sleeps api, then
    /// db). `on` is followed by `wake`, as the switch does. What cuts a first start is asked about here, whoever asks for it.
    pub(crate) fn run_verbs(
        &mut self,
        key: &StackKey,
        verb: Verb,
        targets: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if self.asks_of_first_start(key, Doing::Services(verb, &targets), &[], cx) {
            return;
        }
        self.run_agreed(key, verb, targets, None, cx);
    }

    /// Asks before `doing` when it cuts a first start that the person was not `told` of; `false`: it goes on.
    fn asks_of_first_start(
        &mut self,
        key: &StackKey,
        doing: Doing<'_>,
        told: &[String],
        cx: &mut Context<Self>,
    ) -> bool {
        let st = self.hub.stack(key);
        let due = st.and_then(|st| first_start::question(&st, doing, told));
        let asks = due.is_some();
        if let Some(d) = due {
            self.ask(Some(key), d, cx);
        }
        asks
    }

    /// The same, nothing asked any more; `agreed`: what a reset may delete, as its dialog listed it.
    fn run_agreed(
        &mut self,
        key: &StackKey,
        verb: Verb,
        targets: Vec<String>,
        agreed: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        let busy: Vec<(StackKey, String)> =
            targets.iter().map(|t| (key.clone(), t.clone())).collect();
        self.doing.extend(busy.iter().map(|b| (b.clone(), verb)));
        if verb == Verb::Task
            && let Some(t) = targets.first()
        {
            self.say_going(words::task_started(t), cx);
        }
        cx.notify();
        let (hub, k) = (self.hub.clone(), key.clone());
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .aside(move || {
                    // However it ends, the list of stacks is right when that is said.
                    let _after = Looks(hub.clone());
                    // What a reset deleted and left, to say when it is done.
                    let mut did = None;
                    for (i, t) in targets.iter().enumerate() {
                        let mut verbs = vec![verb];
                        if verb == Verb::On {
                            verbs.push(Verb::Wake);
                        }
                        for v in verbs {
                            let ran = match v {
                                Verb::Reset => {
                                    hub.reset(&k, t, agreed.clone()).map(|said| did = said)
                                }
                                _ => hub.verb(&k, v, t),
                            };
                            if let Err(e) = ran {
                                // A sleep the engine did not follow says what is wrong and what to do on its own,
                                // whole: no "sleep mail failed:" before it to push the fix out of the toast.
                                match &e {
                                    doze_desk::Error::NotDone(said) => {
                                        return Err((said.clone(), true));
                                    }
                                    doze_desk::Error::StillRunning(said) => {
                                        let rest = targets.get(i + 1..).unwrap_or_default();
                                        return Err((goes_on(said, rest), false));
                                    }
                                    _ => {}
                                }
                                let what = format!("{} {t}", v.as_str());
                                let said = format!("{} failed: {}", what.trim_end(), said(&e, v));
                                return Err((said, true));
                            }
                        }
                    }
                    Ok(did)
                })
                .await;
            let _ = this.update(cx, |a, cx| {
                for b in &busy {
                    a.doing.remove(b);
                }
                match done {
                    Err((said, true)) => a.say(said, true, cx),
                    Err((said, false)) => {
                        a.say_going(said, cx);
                    }
                    Ok(Some(did)) => a.say(did, false, cx),
                    Ok(None) => cx.notify(),
                }
            });
        })
        .detach();
    }

    /// Runs a stack's action now: busy while it runs, its failure kept on the stack's page. What cuts a first start is asked
    /// about here, whoever asks for it.
    pub(crate) fn run_stack(
        &mut self,
        key: &StackKey,
        action: StackAction,
        cx: &mut Context<Self>,
    ) {
        if !self.asks_of_first_start(key, Doing::Stack(&action), &[], cx) {
            self.run_stack_now(key, action, cx);
        }
    }

    /// The same, nothing asked any more.
    fn run_stack_now(&mut self, key: &StackKey, action: StackAction, cx: &mut Context<Self>) {
        let Some(st) = self.hub.stack(key) else {
            return;
        };
        if let Some(b) = self.busy_of(key) {
            if super::cut::cuts(&action, b) {
                self.cut(key, action, cx);
            }
            return;
        }
        let cli = self.cli.clone();
        if cli.is_none() && action != StackAction::Remove {
            self.say(NO_DOZE, true, cx);
            return;
        }
        self.busy.insert(key.clone(), action.busy());
        let (named, up) = (action.chosen(), action.busy().heading_up());
        let stops = action.busy() == doze_desk::act::Busy::Stopping;
        self.begun
            .insert(key.clone(), (std::time::Instant::now(), named));
        // The daemon starts or exits under this action: its connection dropping is the action's own doing.
        self.hub.set_acting(key, true);
        self.failed.remove(key);
        // The busy state shows once the action has lasted a moment: one redraw then, none if it is already over.
        self.show_after(super::SHOW_BUSY_AFTER, cx);
        if action.busy() == doze_desk::act::Busy::Stopping {
            self.show_after(super::cut::LONG_STOP, cx);
        }
        let halt = doze_desk::act::Halt::default();
        self.halts.insert(key.clone(), halt.clone());
        if up {
            self.listen(key, cx);
        }
        // "bringing acme up…" says it is under way, and stays its usual time whenever the action ends (Go: the
        // service's say, a toast like any other), unless it was refused before it began.
        let under_way = self.say_going(action.said(&st.name), cx);
        let (k, name, dir) = (key.clone(), st.name.clone(), PathBuf::from(&st.dir));
        let hub = self.hub.clone();
        let (named_so, asks) = (
            name.clone(),
            cli.clone().map(|c| (c, dir.clone(), k.clone())),
        );
        cx.spawn(async move |this, cx| {
            let job = cx.background_executor().aside({
                let k = k.clone();
                move || {
                    let mut without = Vec::new();
                    let ended = match (&action, cli) {
                        (StackAction::Remove, _) => doze_desk::act::remove(&k, &name),
                        (_, Some(cli)) => cli
                            .stack_until(&action, (&name, &dir, &k), &mut without, &halt)
                            .map(|()| String::new()),
                        (_, None) => Ok(String::new()),
                    };
                    hub.refresh();
                    (ended, without)
                }
            });
            let (done, without) = job.await;
            let badly = stops && done.as_ref().is_err_and(|f| !f.kept);
            let left = match (badly, asks) {
                (true, Some(asks)) => super::left::known(asks, cx).await,
                _ => StillRuns::default(),
            };
            let _ = this.update(cx, |a, cx| {
                a.told_without(&k, up && done.is_ok(), without);
                match badly {
                    true => a.stopped_badly(&k, (done, &named_so, left), under_way, cx),
                    false => a.ended(&k, done, under_way, cx),
                }
            });
        })
        .detach();
    }

    /// A stop of `k` did not end well. Whose daemon still runs is up, and says itself how each block is; of another `left` is
    /// what doze knows.
    fn stopped_badly(
        &mut self,
        k: &StackKey,
        (done, name, left): (Result<String, Failure>, &str, StillRuns),
        under_way: u64,
        cx: &mut Context<Self>,
    ) {
        if self.hub.stack(k).is_none_or(|s| s.running) {
            return self.ended(k, done, under_way, cx);
        }
        self.hub.set_acting(k, false);
        self.hub.set_still_runs(k, left);
        let done = done.map_err(|f| f.not_all_stopped(name));
        self.ended(k, done, under_way, cx);
        if !self.busy.contains_key(k) {
            self.look_soon(k, cx);
        }
    }

    /// The action on `k` is over: what was asked instead of it runs now, or how it ended is said.
    fn ended(
        &mut self,
        k: &StackKey,
        done: Result<String, Failure>,
        under_way: u64,
        cx: &mut Context<Self>,
    ) {
        self.busy.remove(k);
        self.begun.remove(k);
        self.halts.remove(k);
        self.hub.set_acting(k, false);
        if let Some(action) = self.instead.remove(k) {
            self.dismiss(under_way, cx);
            self.run_stack(k, action, cx);
            return;
        }
        match done {
            Ok(said) if !said.is_empty() => self.say(said, false, cx),
            Ok(_) => cx.notify(),
            Err(mut f) => {
                let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                f.at = since.map_or(0, |d| u32::try_from(d.as_secs()).unwrap_or(0));
                // The page's banner keeps it and Needs you alerts it, from anywhere (as Go); the line is kept
                // for Recent, with no third toast.
                self.notices
                    .remember(f.said(), std::time::SystemTime::now());
                if f.kept {
                    self.dismiss(under_way, cx);
                }
                self.failed.insert(k.clone(), f.clone());
                self.ask_change(k, &f, cx);
                cx.notify();
            }
        }
    }

    /// Keeps what an action said that `key`'s containers start without. An `up` that worked and said nothing of it takes
    /// the last one's away: the data may be back.
    fn told_without(&mut self, key: &StackKey, up: bool, without: Vec<String>) {
        if without.is_empty() {
            if up {
                self.without.remove(key);
            }
            return;
        }
        let now = std::time::SystemTime::now();
        for line in &without {
            self.notices.remember(line.clone(), now);
        }
        self.without.insert(key.clone(), without);
    }

    /// A module's action on `inst`: input or a question first when it asks for one, then the daemon.
    pub(crate) fn action(
        &mut self,
        key: &StackKey,
        inst: &str,
        a: &doze_desk::page::console::Action,
        cx: &mut Context<Self>,
    ) {
        if !a.fields.is_empty() {
            cx.emit(super::ActsEvent::Form(
                key.clone(),
                inst.to_owned(),
                a.clone(),
            ));
            return;
        }
        let d = doze_desk::act::action_dialog(inst, a);
        if d.needed {
            self.ask(Some(key), d, cx);
        } else {
            self.admin(
                key,
                inst,
                (&a.id, &a.label),
                (&a.resource, String::new()),
                cx,
            );
        }
    }

    /// Runs a module's action and says what it answered (Go `Admin`).
    pub(crate) fn admin(
        &mut self,
        key: &StackKey,
        inst: &str,
        (id, label): (&str, &str),
        (resource, input): (&str, String),
        cx: &mut Context<Self>,
    ) {
        let (hub, k, inst, id, label, resource) = (
            self.hub.clone(),
            key.clone(),
            inst.to_owned(),
            id.to_owned(),
            label.to_owned(),
            resource.to_owned(),
        );
        cx.spawn(async move |this, cx| {
            let said = cx
                .background_executor()
                .aside(move || match hub.admin(&k, &inst, &id, &resource, &input) {
                    Ok(out) if out.is_empty() => (format!("{label} done"), false),
                    Ok(out) => (out, false),
                    Err(doze_desk::Error::StillRunning(said)) => {
                        (format!("{label}: {said}"), false)
                    }
                    Err(e) => (
                        format!("{label}: {}", words::humanise(&e.to_string())),
                        true,
                    ),
                })
                .await;
            let _ = this.update(cx, |a, cx| a.say(said.0, said.1, cx));
        })
        .detach();
    }

    /// Presses a dialog's button: its verb on its targets, a stack's action, or a module's action with what was
    /// typed.
    pub(crate) fn choose(&mut self, ask: &Ask, b: &Button, text: String, cx: &mut Context<Self>) {
        let d = &ask.dialog;
        let Some(key) = &ask.key else { return };
        if d.stack {
            if let Some(a) = StackAction::parse(&b.verb, &b.targets) {
                let a = a.having_shown(&d.shown, &d.left);
                if !self.asks_of_first_start(key, Doing::Stack(&a), &d.cuts, cx) {
                    self.run_stack_now(key, a, cx);
                }
            }
        } else if d.action {
            let resource = b.targets.first().cloned().unwrap_or_default();
            self.admin(key, &d.instance, (&b.verb, &d.title), (&resource, text), cx);
        } else if let Some(v) = Verb::parse(&b.verb) {
            let doing = Doing::Services(v, &b.targets);
            if !self.asks_of_first_start(key, doing, &d.cuts, cx) {
                self.run_agreed(key, v, b.targets.clone(), d.agreed.clone(), cx);
            }
        }
    }

    /// Sets `dir` up the way chosen, then shows its stack.
    pub(crate) fn setup(&mut self, dir: &Path, way: &str, cx: &mut Context<Self>) {
        let Some(cli) = self.cli.clone() else {
            self.say(NO_DOZE, true, cx);
            return;
        };
        let (dir, way) = (dir.to_path_buf(), way.to_owned());
        self.writing = Some((dir.clone(), way.clone()));
        cx.notify();
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let d = dir.clone();
            let done = cx
                .background_executor()
                .aside(move || {
                    let said = doze_desk::act::setup(&cli, &d, &way);
                    hub.refresh();
                    said
                })
                .await;
            let _ = this.update(cx, |a, cx| {
                a.writing = None;
                match done {
                    Ok(said) => {
                        a.say(said, false, cx);
                        cx.emit(ActsEvent::Open(dir));
                    }
                    Err(e) => a.say(e, true, cx),
                }
            });
        })
        .detach();
    }
}

/// Has the hub look for stacks that came or went, when it goes out of scope.
struct Looks(doze_desk::Hub);

impl Drop for Looks {
    fn drop(&mut self) {
        self.0.refresh();
    }
}

/// What is said of a verb that goes on, and of the others it was meant for, which wait for it in order and were not asked.
fn goes_on(said: &str, rest: &[String]) -> String {
    if rest.is_empty() {
        return said.to_owned();
    }
    format!("{said}. Not asked yet: {}", rest.join(", "))
}

/// A verb's failure in a sentence: the daemon's refusal as Go words it, an older daemon as Go explains it.
fn said(e: &doze_desk::Error, v: Verb) -> String {
    let text = e.to_string();
    if text.contains("unknown op") {
        return format!(
            "the stack's daemon is from an older doze and does not know {}; bring the stack down and up to use it",
            v.as_str()
        );
    }
    words::humanise(&text).to_owned()
}
