//! An instance in trouble (Go `instanceItem`, `stuckWaking`): crashing, failed, not ready in time, still waking, or a
//! task whose last run failed; with the port a crash names and who holds it.

use std::time::{Duration, SystemTime};

use doze_display::{self as words, EventKind, Instance, Outcome, State};

use super::items::time_print;
use super::{Fix, FixKind, Item, Place};
use crate::view::StackView;

/// How long a wake may take before doze says so, and how long it must have been silent (Go `stuckFor`, `quietFor`).
const STUCK_FOR: Duration = Duration::from_secs(5 * 60);
const QUIET_FOR: Duration = Duration::from_secs(2 * 60);

/// An instance in trouble: crashing, failed, not ready in time, still waking, or a task whose last run failed.
pub(crate) fn instance_item(
    st: &StackView,
    stack: &str,
    key: &str,
    v: &Instance,
    now: SystemTime,
) -> Option<Item> {
    if let Some(it) = stuck_waking(st, v, now) {
        return Some(it);
    }
    if !words::troubled(v) {
        return None;
    }
    if let Some(s) = &v.shared {
        return Some(shared_item(st, stack, key, v, s));
    }
    let mut it = Item {
        id: format!("instance:{key}/{}", v.name),
        red: true,
        kind: "instance",
        key: key.to_owned(),
        stack: stack.to_owned(),
        instance: v.name.clone(),
        show: Some(Place {
            key: key.to_owned(),
            page: "instance",
            instance: v.name.clone(),
            section: "",
        }),
        ..Item::default()
    };
    if let Some(t) = v.task.as_ref().filter(|t| t.outcome == Outcome::Failed) {
        it.kind = "task";
        it.title = format!("{} failed", v.name);
        it.detail = format!("exit {}", t.exit_code);
        let e = words::first_line(&v.last_error);
        if !e.is_empty() {
            it.detail = format!("{} · {e}", it.detail);
        }
        (it.mono, it.since, it.print) = (true, t.ran_at, time_print(t.ran_at));
        it.fixes = vec![
            Fix::new("Run again", FixKind::Do).verb("task").primary(),
            Fix::new("Output", FixKind::Show),
        ];
        return Some(it);
    }
    let err = words::first_line(&v.last_error).to_owned();
    // What it keeps hitting, without the count: the same words for the whole streak.
    let cause = words::cause(&v.last_error).to_owned();
    // Since is the last time the journal saw it crash or fail.
    it.since = st
        .events
        .iter()
        .rev()
        .find(|e| e.instance == v.name && matches!(e.kind.as_str(), "crash" | "failed" | "give_up"))
        .and_then(|e| e.time.to_system_time());
    (it.title, it.detail) = said(v, &err, &cause, now);
    it.mono = !err.is_empty() && it.detail == err;
    // The daemon's own word for the state, as Go's print has it, so a choice put aside in either app holds in both.
    // The cause, not the whole line: a count that moves with each failure would bring a put-aside item back each time.
    let wire = st.instance(&v.name).map_or("", |w| w.state.as_str());
    it.print = format!("{wire}|{cause}");
    it.fixes = vec![
        Fix::new("Restart", FixKind::Do).verb("restart").primary(),
        Fix::new("Logs", FixKind::Show),
    ];
    held_port(&mut it, v);
    Some(it)
}

/// A container shared with other stacks: this stack's own part of it that could not be made, or the container itself,
/// which is one item however many stacks use it. What is done about either is done in Containers.
fn shared_item(st: &StackView, stack: &str, key: &str, v: &Instance, s: &words::Shared) -> Item {
    let wire = st.instance(&v.name);
    let (mine, what) = (
        words::look(v) == words::Look::SetupFailed,
        crate::shared::short(&s.image),
    );
    let why = if mine {
        wire.and_then(|w| w.used_by.first())
            .map_or("", |u| u.why.as_str())
    } else {
        v.last_error.as_str()
    };
    let why = words::first_line(why).to_owned();
    Item {
        id: if mine {
            format!("instance:{key}/{}", v.name)
        } else {
            format!("shared:{}", crate::shared::key(&s.image))
        },
        print: format!("{}|{}", words::look(v).word(), words::cause(&why)),
        red: true,
        kind: "instance",
        key: key.to_owned(),
        stack: if mine {
            stack.to_owned()
        } else {
            String::new()
        },
        instance: v.name.clone(),
        title: if mine {
            format!("{}’s setup failed", v.name)
        } else {
            format!("the shared {what} failed to start")
        },
        detail: if why.is_empty() {
            "its log says why".to_owned()
        } else {
            why
        },
        fixes: vec![Fix::new("Show in Containers", FixKind::Show).primary()],
        show: Some(Place {
            key: key.to_owned(),
            page: "instance",
            instance: v.name.clone(),
            section: "",
        }),
        ..Item::default()
    }
}

/// The item's title and detail: not ready, gave up, crashing, a failed start in its streak, or stopped.
fn said(v: &Instance, err: &str, cause: &str, now: SystemTime) -> (String, String) {
    let name = &v.name;
    if v.last_error.contains("not become ready") {
        (
            format!("{name} did not become ready"),
            "it started but never answered; its logs usually say why".into(),
        )
    } else if words::gave_up(v) {
        (
            format!("{name} keeps failing"),
            format!(
                "{cause} · {} in a row; doze stopped trying: restart it once that is fixed",
                v.restart_count
            ),
        )
    } else if v.state == State::Crashing {
        (
            format!("{name} keeps crashing"),
            crash_detail(cause, v, now),
        )
    } else if v.restart_max > 0 {
        // A start that failed: a connection tries again after the backoff, until the budget is spent.
        let title = if v.restart_count > 1 {
            format!("{name} keeps failing to start")
        } else {
            format!("{name} failed to start")
        };
        (title, crash_detail(cause, v, now))
    } else {
        (format!("{name} stopped and waits for you"), err.to_owned())
    }
}

/// The first error line and the try count: "boom · try 3 of 5, next in 4s".
fn crash_detail(err: &str, v: &Instance, now: SystemTime) -> String {
    if v.restart_max == 0 {
        return err.to_owned();
    }
    let mut try_ = format!("try {} of {}", v.restart_count, v.restart_max);
    if let Some(next) = v.next_restart
        && let Ok(d) = next.duration_since(now)
    {
        try_ = format!("{try_}, next in {}", words::seconds_to_go(d));
    }
    if err.is_empty() {
        try_
    } else {
        format!("{err} · {try_}")
    }
}

/// A crash on a port something else holds, as its daemon found it (`held_by`): say who, and when it is a process
/// doze did not start, offer to stop it.
fn held_port(it: &mut Item, v: &Instance) {
    let Some(h) = v.held_by.as_ref() else { return };
    it.detail = format!("port {} is held by {}", h.port, h.who());
    it.mono = false;
    if v.state == State::Crashing && v.restart_max > 0 {
        it.detail = format!(
            "{} · try {} of {}",
            it.detail, v.restart_count, v.restart_max
        );
    }
    if !h.stranger() {
        return;
    }
    it.fixes = vec![
        Fix {
            pid: h.pid,
            ..Fix::new(
                format!("Stop pid {} and start {}", h.pid, v.name),
                FixKind::Holder,
            )
            .primary()
        },
        Fix::new("Show", FixKind::Show),
    ];
}

/// An instance waking for five minutes with no journal word from it for two (Go `stuckWaking`; D8's third rule).
#[must_use]
pub fn stuck_waking(st: &StackView, v: &Instance, now: SystemTime) -> Option<Item> {
    if v.state != State::Booting {
        return None;
    }
    let mine: Vec<_> = st
        .events
        .iter()
        .rev()
        .filter(|e| e.instance == v.name)
        .collect();
    let heard = mine.first().and_then(|e| e.time.to_system_time())?;
    let woke = mine
        .iter()
        .find(|e| EventKind::parse(&e.kind) == EventKind::Wake)
        .and_then(|e| e.time.to_system_time())?;
    let since = |t: SystemTime| now.duration_since(t).unwrap_or_default();
    if since(woke) < STUCK_FOR || since(heard) < QUIET_FOR {
        return None;
    }
    let key = st.key.dir().to_string_lossy().into_owned();
    Some(Item {
        id: format!("instance:{key}/{}", v.name),
        print: format!("stuck|{}", time_print(Some(woke))),
        red: true,
        kind: "instance",
        key: key.clone(),
        stack: st.name.clone(),
        instance: v.name.clone(),
        title: format!("{} is still waking", v.name),
        detail: format!(
            "for {}, with no word from it for {}; its logs usually say why",
            words::ago(since(woke)),
            words::ago(since(heard))
        ),
        since: Some(woke),
        fixes: vec![
            Fix::new("Restart", FixKind::Do).verb("restart").primary(),
            Fix::new("Logs", FixKind::Show),
        ],
        show: Some(Place {
            key,
            page: "instance",
            instance: v.name.clone(),
            section: "",
        }),
        ..Item::default()
    })
}
