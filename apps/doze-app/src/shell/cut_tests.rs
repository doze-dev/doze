//! Ending what is under way: "Stop starting" while an Up waits for something, and "Stop it now" while a Down does.
#![allow(clippy::unwrap_used)]
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]

use std::time::{Duration, Instant};

use doze_desk::StackKey;
use doze_desk::act::{Busy, StackAction};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::tests::window_from;
use super::{Root, Screen};
use crate::act::Acts;
use crate::source::Source;

/// A doze whose `up` and `down` never end, and whose `down --now` does.
const HANGS: &str = r#"#!/bin/sh
echo "$*" >> "$DOZE_HOME/calls"
case "$*" in
  *--now*) echo '{"schema":"doze/v1","command":"doze down","ok":true}'; exit 0;;
esac
exec sleep 60
"#;

struct Bench<'a> {
    src: Source,
    acts: Entity<Acts>,
    key: StackKey,
    vcx: &'a mut VisualTestContext,
    root: Entity<Root>,
}

impl Bench<'_> {
    fn stack(&mut self, a: StackAction) {
        let (acts, key) = (self.acts.clone(), self.key.clone());
        self.vcx
            .update(|_, cx| acts.update(cx, |x, cx| x.stack(&key, a, cx)));
    }

    fn calls(&self) -> Vec<String> {
        let all = std::fs::read_to_string(self.src.hub.home().join("calls")).unwrap_or_default();
        all.lines().map(str::to_owned).collect()
    }

    fn until(&mut self, what: &str, ok: impl Fn(&mut Self) -> bool) {
        let start = Instant::now();
        while !ok(self) {
            assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
            self.vcx.run_until_parked();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn busy(&mut self) -> Option<Busy> {
        self.vcx
            .update(|_, cx| self.acts.read(cx).busy_of(&self.key))
    }

    /// The words of the button that ends what runs, drawn after `wait`.
    fn way_out(&mut self, wait: Duration) -> Option<&'static str> {
        let key = self.key.clone();
        let (root, acts) = (self.root.clone(), self.acts.clone());
        self.vcx.update(|window, cx| {
            acts.update(cx, |a, cx| a.age(&key, wait, cx));
            root.update(cx, |r, cx| r.go(Screen::Stack(key), window, cx));
        });
        self.vcx.run_until_parked();
        self.vcx.update(|_, cx| {
            let page = self.root.read(cx).overview.read(cx);
            page.way_out(cx).map(|w| w.0)
        })
    }
}

#[gpui::test]
fn a_start_and_a_stop_that_hang_are_ended_by_the_person(cx: &mut TestAppContext) {
    let src = Source::fixture("shop", None, None).unwrap();
    doze_os::fs::write_script(&src.hub.home().join("bin/doze"), HANGS).unwrap();
    let (src, root, vcx) = window_from(cx, src);
    vcx.executor().allow_parking();
    crate::aside::for_real_here();
    let named = src.hub.stacks().into_iter().find(|s| s.name == "acme");
    let acts = vcx.update(|_, cx| root.read(cx).acts.clone());
    let key = named.unwrap().key;
    let mut b = Bench {
        src,
        acts,
        key,
        vcx,
        root,
    };
    let (acts, key) = (b.acts.clone(), b.key.clone());
    b.vcx
        .update(|_, cx| acts.update(cx, |a, cx| a.run_stack(&key, StackAction::UpLast, cx)));
    b.until("up runs", |b| b.calls().len() == 1);
    assert_eq!(b.way_out(Duration::from_secs(1)), Some("Stop starting"));
    // The page says so, and not that the stack is stopped.
    let says = b.vcx.update(|_, cx| {
        let page = b.root.read(cx).overview.read(cx);
        page.starting(cx).map(|s| s.0)
    });
    assert_eq!(says, Some("Starting"));

    // Down ends it, and runs once it has ended; it is not said to have failed.
    b.stack(StackAction::Down);
    assert_eq!(b.busy(), Some(Busy::Stopping));
    b.until("down runs", |b| b.calls().len() == 2);
    assert_eq!(b.busy(), Some(Busy::Stopping));
    assert_eq!(b.way_out(Duration::from_secs(1)), None);
    assert_eq!(b.way_out(Duration::from_secs(10)), Some("Stop it now…"));

    // Asked first, then the stop that hangs is ended too.
    b.stack(StackAction::DownNow);
    assert_eq!(b.calls().len(), 2);
    b.vcx.run_until_parked();
    b.vcx.simulate_keystrokes("escape");
    b.vcx
        .update(|_, cx| acts.update(cx, |a, cx| a.run_stack(&key, StackAction::DownNow, cx)));
    b.until("it is over", |b| b.busy().is_none());
    let (ran, dir) = (b.calls(), b.src.hub.stack(&b.key).unwrap().dir);
    assert_eq!(
        ran,
        [
            "--json -y up --last".to_owned(),
            format!("--json -y down -c {dir}/doze.hcl"),
            format!("--json -y down --now -c {dir}/doze.hcl"),
        ]
    );
    let failed = b.vcx.update(|_, cx| b.acts.read(cx).failed.len());
    assert_eq!(failed, 0);
}

/// `doze down` says that something still runs, while the daemon has gone: the stack is not shown as stopped.
#[gpui::test]
fn a_stop_that_leaves_something_running_is_not_shown_as_stopped(cx: &mut TestAppContext) {
    const LEAVES: &str = r#"#!/bin/sh
case "$*" in
  *status*) echo '{"schema":"doze/v1","ok":true,"data":{"services":[
    {"name":"db","group":"container","state":"running","left":"left running (pid 71)"},
    {"name":"api","group":"app","state":"stopped"}]}}'; exit 0;;
esac
echo '{"schema":"doze/v1","ok":false,"error":{"code":"still_running","message":"db (pid 71) still runs","exit":1}}'
exit 1
"#;
    let src = Source::fixture("shop", None, None).unwrap();
    doze_os::fs::write_script(&src.hub.home().join("bin/doze"), LEAVES).unwrap();
    let (src, root, vcx) = window_from(cx, src);
    vcx.executor().allow_parking();
    let acme = || src.hub.stacks().into_iter().find(|s| s.name == "acme");
    let key = acme().unwrap().key;
    let acts = vcx.update(|_, cx| root.read(cx).acts.clone());
    let need = |vcx: &mut VisualTestContext| {
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            root.update(cx, |r, cx| r.refresh(cx));
            let l = root.read(cx).library.read(cx);
            let card = l.pulse.cards.iter().find(|c| c.name == "acme").unwrap();
            card.state.first().unwrap().text.clone()
        })
    };
    assert_eq!(need(vcx), "stopped");
    vcx.update(|_, cx| acts.update(cx, |a, cx| a.run_stack(&key, StackAction::Down, cx)));
    vcx.run_until_parked();
    // Each block as doze knows it, and one it said nothing of as unknown.
    let known = doze_desk::still_runs::StillRuns::read(Some(
        r#"{"data":{"services":[
        {"name":"db","group":"container","state":"running","left":"left running (pid 71)"},
        {"name":"api","group":"app","state":"stopped"}]}}"#,
    ));
    assert_eq!(acme().unwrap().still_runs.as_deref(), Some(&known));
    // It cannot be put away while it is so, and says it once.
    let said = vcx.update(|_, cx| {
        acts.update(cx, |a, cx| a.dismiss_failure(&key, cx));
        acts.read(cx).failed.get(&key).map(|f| f.what.clone())
    });
    assert_eq!(said.as_deref(), Some("Not all of acme stopped"));
    assert_eq!(need(vcx), doze_desk::library::NOT_ALL_STOPPED);
    // What to do is to stop it again, not to start it.
    let again = vcx.update(|_, cx| {
        let items = &root.read(cx).attn.list.items;
        let it = items.iter().find(|i| i.kind == "failed").unwrap();
        it.fixes.first().map(|f| (f.label.clone(), f.verb))
    });
    let label = doze_desk::attention::STOP_AGAIN.to_owned();
    assert_eq!(again, Some((label, "down")));
    // The next action on it asks anew.
    src.hub.set_acting(&key, true);
    assert_eq!(acme().unwrap().still_runs, None);
}
