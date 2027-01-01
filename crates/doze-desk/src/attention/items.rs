//! What is wrong with a stack now (Go `StackItems`): its files gone, a failed action, its daemon ended unasked or not
//! answering, its instances in trouble, its doze.hcl not loading or changed.

use std::time::{Duration, SystemTime};

use doze_display as words;

use super::trouble::instance_item;
use super::{Fix, FixKind, Item, Place};
use crate::conn::Conn;
use crate::overview::{ConfigChanged, ConfigError};
use crate::view::StackView;

/// A stack action that failed (Go `view.StackFailure`): the one the stack's page keeps ([`crate::act::Failure`]).
pub use crate::act::Failure as StackFailure;

/// What the app knows about a stack beyond the hub (Go `view.StackFacts`).
#[derive(Debug, Default)]
pub struct StackFacts<'a> {
    pub failed: Option<&'a StackFailure>,
    /// The data its containers start without since its last up ([`crate::act::Left`]).
    pub without: &'a [String],
    pub config: Option<&'a ConfigError>,
    pub changed: Option<&'a ConfigChanged>,
    /// The saved file's time: what "changed" says for Not now (the words, "4m ago", move on their own).
    pub changed_at: Option<SystemTime>,
    /// "the folder is gone", "doze.hcl is gone", or empty.
    pub missing: &'a str,
}

pub(crate) fn time_print(t: Option<SystemTime>) -> String {
    t.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or_else(String::new, |d| d.as_nanos().to_string())
}

fn ago(now: SystemTime, then: Option<SystemTime>) -> String {
    words::ago(then.map_or_else(Duration::default, |t| {
        now.duration_since(t).unwrap_or_default()
    }))
}

/// The base name of a folder.
fn base(dir: &str) -> &str {
    dir.trim_end_matches('/').rsplit('/').next().unwrap_or(dir)
}

/// A stack's items: its instances in trouble, then the stack itself (Go `StackItems`).
#[must_use]
pub fn stack_items(st: &StackView, f: &StackFacts<'_>, now: SystemTime) -> Vec<Item> {
    let name = if st.name.is_empty() {
        base(&st.dir).to_owned()
    } else {
        st.name.clone()
    };
    let key = st.key.dir().to_string_lossy().into_owned();
    let base_item = |id: &str, kind| Item {
        id: format!("{id}:{key}"),
        kind,
        key: key.clone(),
        stack: name.clone(),
        show: Some(Place {
            key: key.clone(),
            page: "home",
            ..Place::default()
        }),
        ..Item::default()
    };
    if !f.missing.is_empty() {
        // Nothing else about a stack whose files are gone is worth saying.
        return vec![gone_item(
            base_item("missing", "missing"),
            f.missing,
            st,
            &name,
        )];
    }
    let mut out = Vec::new();
    if st.folder.silent.is_some() {
        out.push(folder_item(base_item("folder", "folder"), st, &name));
    }
    if let Some(fail) = f.failed {
        out.push(failed_item(base_item("failed", "failed"), fail, st));
    }
    out.extend(without_item(
        base_item("without", "without"),
        f.without,
        &name,
    ));
    out.extend(ended_item(base_item("ended", "ended"), st, &name, now));
    out.extend(daemon_item(base_item("daemon", "daemon"), st, &name, now));
    if st.running && st.link.conn == Conn::Live {
        let snap = st.words();
        out.extend(
            snap.instances
                .iter()
                .filter_map(|v| instance_item(st, &name, &key, v, now)),
        );
        out.extend(
            snap.instances
                .iter()
                .flat_map(|v| super::health::health_items(&name, &key, v)),
        );
    }
    out.extend(config_item(
        base_item("config", "config"),
        base_item("changed", "changed"),
        st,
        &name,
        f,
    ));
    out
}

/// Its folder or its doze.hcl is gone.
fn gone_item(base: Item, missing: &str, st: &StackView, name: &str) -> Item {
    let what = if missing == "doze.hcl is gone" {
        "doze.hcl is gone"
    } else {
        "folder is gone"
    };
    let home = words::home();
    Item {
        print: missing.to_owned(),
        title: format!("{name}'s {what}"),
        detail: format!(
            "{} was moved or deleted",
            words::tilde(&st.dir, home.as_deref())
        ),
        fixes: vec![Fix::new("Remove…", FixKind::Stack).verb("remove").primary()],
        show: None,
        ..base
    }
}

/// Its folder does not answer: only the person can bring its disk back.
fn folder_item(base: Item, st: &StackView, name: &str) -> Item {
    let dir = words::tilde(&st.dir, words::home().as_deref());
    Item {
        print: time_print(st.folder.silent),
        since: st.folder.silent,
        title: format!("The folder of {name} does not answer"),
        detail: format!(
            "the disk or the network of {dir} may be away; connect it again, and doze goes on by itself"
        ),
        ..base
    }
}

/// The data its containers start without: put away on the stack's page, where all of it is read.
fn without_item(base: Item, without: &[String], name: &str) -> Option<Item> {
    let detail = without.join(" ");
    (!detail.is_empty()).then(|| Item {
        print: detail.clone(),
        title: crate::act::unused_data(name),
        detail,
        fixes: vec![Fix::new("Show", FixKind::Show)],
        ..base
    })
}

/// It ran until the computer restarted, was to come back asleep, and could not.
fn not_back_item(base: Item, st: &StackView, name: &str) -> Option<Item> {
    (!st.running).then(|| Item {
        print: st.not_back.clone(),
        title: format!("{name} did not come back after the restart"),
        detail: st.not_back.clone(),
        fixes: vec![
            Fix::new("Up as last time", FixKind::Stack)
                .verb("up-last")
                .primary(),
        ],
        ..base
    })
}

/// Up was the last thing asked of a stack, and nothing runs: its daemon ended without doze down. The 30 s are a
/// start's own moment before the daemon is seen. One that a restart of the computer ended is no such thing: it comes back
/// by itself, or the person has turned that off.
fn ended_item(base: Item, st: &StackView, name: &str, now: SystemTime) -> Option<Item> {
    if !st.not_back.is_empty() {
        return not_back_item(base, st, name);
    }
    let up = st.last_up?;
    if st.running
        || st.ended_by_restart
        || st.last_down.is_some_and(|d| up <= d)
        || now.duration_since(up).unwrap_or_default() <= Duration::from_secs(30)
    {
        return None;
    }
    {
        Some(Item {
            print: time_print(Some(up)),
            red: true,
            title: format!("{name} stopped without being asked"),
            detail: format!(
                "it was up {} ago and nothing ran doze down; its daemon ended (a crash or a kill)",
                ago(now, Some(up))
            ),
            since: Some(up),
            fixes: vec![
                Fix::new("Up as last time", FixKind::Stack)
                    .verb("up-last")
                    .primary(),
            ],
            ..base
        })
    }
}

/// A running stack whose daemon stopped answering: for [`crate::LOST_AFTER`], with no action of this app on it (a
/// daemon exits on every down and starts on every up, and the connection drops a moment before the stack is seen
/// stopped, or comes a moment after it is seen running).
fn daemon_item(base: Item, st: &StackView, name: &str, now: SystemTime) -> Option<Item> {
    st.daemon_lost(now).then(|| Item {
        // Each time it stops answering is another one.
        print: time_print(st.link.down_since),
        red: true,
        title: format!("doze does not answer for {name}"),
        detail: match st.may_be_ended(now) {
            true => format!(
                "last heard {} ago; if it stays like this, stop it now, then switch {name} on again",
                ago(now, st.link.last_frame)
            ),
            false => format!(
                "last heard {} ago; doze keeps asking",
                ago(now, st.link.last_frame)
            ),
        },
        since: st.link.down_since,
        fixes: (st.may_be_ended(now).then(|| {
            Fix::new("Stop it now…", FixKind::Stack)
                .verb("down-now")
                .primary()
        }))
        .into_iter()
        .collect(),
        ..base
    })
}

/// For a stop that did not end well.
pub const STOP_AGAIN: &str = "Stop it again";

/// A failed stack action.
fn failed_item(base: Item, fail: &StackFailure, st: &StackView) -> Item {
    let mut it = Item {
        red: true,
        title: fail.what.clone(),
        detail: fail.problem.clone(),
        ..base
    };
    if let Some(c) = &fail.config {
        let file = base_of_path(&c.file);
        if c.line > 0 {
            it.detail = format!("{file} line {}: {}", c.line, c.summary);
        }
        it.fixes.push(Fix {
            path: c.file.clone(),
            ..Fix::new(format!("Edit {file}"), FixKind::Edit).primary()
        });
    }
    if it.detail.is_empty()
        && let Some(last) = fail.lines.last()
    {
        (it.detail, it.mono) = (last.clone(), true);
    }
    if fail.kept {
        // First: the bell shows one line, and cuts it.
        it.detail.insert_str(0, "nothing was stopped · ");
    }
    it.print = format!("{}|{}|{}", it.title, it.detail, fail.at);
    if st.still_runs.is_some() {
        it.fixes
            .push(Fix::new(STOP_AGAIN, FixKind::Stack).verb("down").primary());
    } else if !st.running {
        let mut up = Fix::new("Try again", FixKind::Stack).verb("up-last");
        up.primary = fail.config.is_none();
        it.fixes.push(up);
    }
    it.fixes.push(Fix::new("Dismiss", FixKind::Dismiss));
    it
}

fn base_of_path(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

/// doze.hcl does not load, or changed since the stack read it.
fn config_item(
    base: Item,
    changed: Item,
    st: &StackView,
    name: &str,
    f: &StackFacts<'_>,
) -> Option<Item> {
    if let Some(c) = f.config {
        let mut it = Item {
            title: format!("{name}'s doze.hcl does not load"),
            detail: c.summary.clone(),
            fixes: vec![Fix {
                path: c.file.clone(),
                ..Fix::new("Edit doze.hcl", FixKind::Edit).primary()
            }],
            ..base
        };
        if c.line > 0 {
            it.detail = format!("line {} · {}", c.line, c.summary);
        }
        it.print.clone_from(&it.detail);
        if st.running {
            it.detail.push_str(" · the file it started with runs on");
        }
        return Some(it);
    }
    let ch = f.changed.filter(|_| st.running)?;
    Some(Item {
        print: time_print(f.changed_at),
        title: format!("{} changed", ch.what),
        detail: format!("{}; restart {name} to run it", ch.text),
        fixes: vec![
            Fix::new(format!("Restart {name}"), FixKind::Stack)
                .verb("restart")
                .primary(),
        ],
        ..changed
    })
}
