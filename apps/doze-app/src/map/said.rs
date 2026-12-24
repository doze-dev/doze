//! A small map's detail card in Go's words (Go `flow.card`): the head ("Go · 84 MB · awake"), then what it needs
//! ("api, auth · and db, cache below"), who needs it ("web · it keeps it awake"), and what runs before it ("migrate ✓
//! · seed not run", toned, with how long ago). The calls, callers and uses are the layout's; what each instance is
//! comes from the snapshot, kept on the page ([`Said`]).

use std::collections::HashMap;
use std::time::SystemTime;

use doze_display::{self as words, Holder, Kind, Outcome, State};
use doze_map::{Card, CardId, Layout, Role};

/// What the detail card says of one instance, beyond the layout.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Said {
    /// "Go · 84 MB · awake".
    pub(crate) head: String,
    /// Its dependants that hold it awake.
    pub(crate) held_by: Vec<String>,
    /// The tasks it needs, each as the row says it: name, how it stands, when it last ran.
    pub(crate) tasks: Vec<(String, TaskIs, Option<SystemTime>)>,
    /// A task: its own last run, "migrate ✓ 16m ago".
    pub(crate) last_run: Option<(String, &'static str)>,
    /// A task: the apps it runs before.
    pub(crate) task: bool,
}

/// How a setup task stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TaskIs {
    Running,
    NotRun,
    Failed,
    Done,
}

/// One row: its key, its words, their tone (`ok`, `cool`, `dim`, `bad`, or plain) and a dim tail.
pub(crate) type Line = (&'static str, String, &'static str, String);

fn lang_name(run: &str) -> &'static str {
    match doze_map::Lang::of(run) {
        Some(doze_map::Lang::Go) => "Go",
        Some(doze_map::Lang::Py) => "Python",
        Some(doze_map::Lang::Ts) => "TypeScript",
        Some(doze_map::Lang::Js) => "JavaScript",
        _ => "",
    }
}

fn task_is(t: &words::Instance) -> TaskIs {
    match (&t.state, &t.task) {
        (State::Booting, _) => TaskIs::Running,
        (_, None) => TaskIs::NotRun,
        (_, Some(r)) if r.outcome == Outcome::Failed => TaskIs::Failed,
        _ => TaskIs::Done,
    }
}

/// What the detail card says of every instance on the stack.
pub(crate) fn said_of(snap: &words::Snapshot, now: SystemTime) -> HashMap<String, Said> {
    let mut out = HashMap::new();
    for v in &snap.instances {
        let mut head: Vec<String> = Vec::new();
        // A band card says what it is first (Go `share`): "brought in by you", else its engine ("postgres 16").
        match v.kind {
            Kind::Service => head.push("brought in by you".to_owned()),
            // A container block: its own word, never a module's engine.
            Kind::Container if v.shared.is_some() => head.push("shared container".to_owned()),
            Kind::Container => head.push("container".to_owned()),
            Kind::Use => head.push("shared container".to_owned()),
            Kind::App | Kind::Task => {}
            _ => {
                let e = crate::model::engine_version(v);
                head.push(if e.is_empty() { "module".to_owned() } else { e });
            }
        }
        let lang = lang_name(&v.run);
        if !lang.is_empty() {
            head.push(lang.to_owned());
        }
        if v.kind == Kind::Task {
            head.push("task".to_owned());
        }
        if words::awake_now(v) && v.ram > 0 && v.shared.is_none() {
            head.push(words::mb(i64::try_from(v.ram).unwrap_or(i64::MAX)));
        }
        head.push(words::look(v).word().to_owned());
        let tasks = v
            .needs
            .iter()
            .filter_map(|n| snap.find(n))
            .filter(|t| t.kind == Kind::Task)
            .map(|t| {
                (
                    t.name.clone(),
                    task_is(t),
                    t.task.as_ref().and_then(|r| r.ran_at),
                )
            })
            .collect();
        let last_run = (v.kind == Kind::Task).then(|| {
            let ago = |at: Option<SystemTime>| {
                at.and_then(|a| now.duration_since(a).ok())
                    .map(words::ago)
                    .unwrap_or_default()
            };
            let at = v.task.as_ref().and_then(|r| r.ran_at);
            last_run_said(&v.name, task_is(v), &ago(at))
        });
        let held_by = v
            .holders
            .iter()
            .filter_map(|h| match h {
                Holder::Dependant(n) => Some(n.clone()),
                _ => None,
            })
            .collect();
        out.insert(
            v.name.clone(),
            Said {
                head: head.join(" · "),
                held_by,
                tasks,
                last_run,
                task: v.kind == Kind::Task,
            },
        );
    }
    out
}

fn and_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The rows of a small map's detail card for `c` (Go `card`, and `share` for a band card).
pub(crate) fn lines(l: &Layout, c: &Card, s: &Said, now: SystemTime) -> Vec<Line> {
    let names = |ids: &[CardId], only_apps: bool| -> Vec<String> {
        ids.iter()
            .filter_map(|i| l.card(*i))
            .filter(|c| !only_apps || c.kind == doze_map::Kind::App)
            .map(|c| c.name.clone())
            .collect()
    };
    if c.role == Role::Shared {
        let users = names(&c.uses, false);
        let v = if users.is_empty() {
            "no app".to_owned()
        } else {
            users.join(", ")
        };
        return vec![("used by", v, "", String::new())];
    }
    if s.task {
        let before = and_list(&names(&c.callers, false));
        let (run, tone) = s.last_run.clone().unwrap_or_default();
        return vec![
            ("before", before, "", String::new()),
            ("last run", run, tone, String::new()),
        ];
    }
    let calls = names(&c.calls, true);
    let uses = names(&c.uses, false);
    let mut needs = calls.join(", ");
    if !uses.is_empty() {
        if !needs.is_empty() {
            needs.push_str(" · and ");
        }
        needs.push_str(&format!("{} below", uses.join(", ")));
    }
    if needs.is_empty() {
        needs = "nothing".into();
    }
    let callers = names(&reading_order(l, &c.callers), false);
    let by = if callers.is_empty() {
        "nobody calls it".to_owned()
    } else {
        let holding: Vec<String> = callers
            .iter()
            .filter(|c| s.held_by.contains(c))
            .cloned()
            .collect();
        let mut by = callers.join(", ");
        if holding.len() == callers.len() && callers.len() > 1 {
            by.push_str(" · they keep it awake");
        } else if holding.len() == 1 && callers.len() == 1 {
            by.push_str(" · it keeps it awake");
        } else if !holding.is_empty() {
            by.push_str(&format!(" · {} keep it awake", and_list(&holding)));
        }
        by
    };
    vec![
        ("needs", needs, "", String::new()),
        ("needed by", by, "", String::new()),
        before_it(s, now),
    ]
}

/// Cards in the map's reading order (Go `flow.ranked`: column by column, top to bottom in each): a caller's card stands
/// in the flow, so its column is its x and its slot its y. Ties keep their order.
pub(crate) fn reading_order(l: &Layout, ids: &[CardId]) -> Vec<CardId> {
    let mut out = ids.to_vec();
    let at = |id: &CardId| {
        l.card(*id)
            .map_or((f64::MAX, f64::MAX), |c| (c.rect.x, c.rect.y))
    };
    out.sort_by(|a, b| {
        at(a)
            .partial_cmp(&at(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// A task's own "last run" line and its tone, toned as "before it" tones the same states: a task that ran well is
/// not an alarm, and one that has not run yet is only quiet.
fn last_run_said(name: &str, is: TaskIs, ago: &str) -> (String, &'static str) {
    match is {
        TaskIs::Running => (format!("{name} running"), "cool"),
        TaskIs::NotRun => (format!("{name} not run yet"), "dim"),
        TaskIs::Failed => (format!("{name} failed {ago} ago"), "bad"),
        TaskIs::Done => (format!("{name} ✓ {ago} ago"), "ok"),
    }
}

/// "before it": the setup tasks it needs, toned by the worst of them, and how long ago the last one ran.
fn before_it(s: &Said, now: SystemTime) -> Line {
    if s.tasks.is_empty() {
        return ("before it", "nothing".into(), "dim", String::new());
    }
    let mut tone = "ok";
    let mut last: Option<SystemTime> = None;
    let mut said = Vec::new();
    for (name, is, at) in &s.tasks {
        match is {
            TaskIs::Running => {
                said.push(format!("{name} running"));
                if tone == "ok" {
                    tone = "cool";
                }
            }
            TaskIs::NotRun => {
                said.push(format!("{name} not run"));
                if tone == "ok" {
                    tone = "dim";
                }
            }
            TaskIs::Failed => {
                said.push(format!("{name} ✗"));
                tone = "bad";
            }
            TaskIs::Done => said.push(format!("{name} ✓")),
        }
        if let Some(a) = at
            && last.is_none_or(|l| *a > l)
        {
            last = Some(*a);
        }
    }
    let dim = last
        .and_then(|l| now.duration_since(l).ok())
        .map(|d| format!("{} ago", words::ago(d)))
        .unwrap_or_default();
    ("before it", said.join(" · "), tone, dim)
}

#[cfg(test)]
mod tests {
    use doze_map::{Instance, Kind, Mapper, Options};

    use super::{TaskIs, last_run_said, reading_order};

    /// Only a task that failed is drawn as an alarm: one that ran well was red too.
    #[test]
    fn a_task_that_ran_well_is_not_drawn_as_failed() {
        let tone = |is| last_run_said("migrate", is, "2m").1;
        assert_eq!(tone(TaskIs::Done), "ok");
        assert_eq!(tone(TaskIs::NotRun), "dim");
        assert_eq!(tone(TaskIs::Running), "cool");
        assert_eq!(tone(TaskIs::Failed), "bad");
        assert_eq!(
            last_run_said("migrate", TaskIs::Done, "2m").0,
            "migrate ✓ 2m ago"
        );
    }

    /// "needed by" lists the callers in the map's reading order (Go `flow.ranked`), not the order they were read in.
    #[test]
    fn callers_read_column_by_column() {
        let ins = [
            Instance::new("edge", Kind::App, &["late", "core"]),
            Instance::new("late", Kind::App, &["core"]),
            Instance::new("side", Kind::App, &["core"]),
            Instance::new("core", Kind::App, &[]),
        ];
        let l = Mapper::new(Options::default()).layout(&ins);
        let core = l.card_named("core").expect("core");
        let callers = l.card(core).expect("card").callers.clone();
        assert_eq!(callers.len(), 3);
        let at = |id| {
            let c = l.card(id).expect("card");
            (c.rect.x, c.rect.y)
        };
        let ordered = reading_order(&l, &callers);
        assert!(ordered.windows(2).all(|w| at(w[0]) <= at(w[1])));
        // `late` is called by `edge`, so it stands a column to the right of it: it reads after.
        let pos = |n: &str| {
            let id = l.card_named(n).expect("card");
            ordered.iter().position(|&x| x == id).expect("caller")
        };
        assert!(pos("edge") < pos("late"));
    }
}
