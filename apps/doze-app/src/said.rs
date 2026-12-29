//! `doze-app said --home PATH`: what the screens say of the shared containers, without a window: the app's own hub and its
//! keeper on a real doze home, read through the models the pages are drawn from. One line of JSON whenever that changes,
//! with the time; a line on stdin is an act (`sleep postgres-18`, `reset analytics`), done as its button does it. `up shop`
//! starts a stack as last time and answers with the question it leads to, if any, which `yes shop` says yes to. For the
//! proof that the screens and the commands say the same (`tools/machine-test/shared-screens.ts`).

use std::collections::HashMap;
use std::io::{BufRead as _, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use doze_containers_view::shared::Agreed;
use doze_desk::Hub;
use doze_desk::act::{Cli, Dialog, StackAction};
use doze_desk::containers::{Census, containers, order};
use doze_desk::shared::{self, SharedAct};
use doze_display as words;
use serde_json::{Value, json};

pub(crate) fn run(home: PathBuf, doze: Option<PathBuf>) -> ExitCode {
    let source = crate::source::Source::live(home.clone(), None);
    let starts = Arc::new(Starts {
        cli: doze.map(|program| Cli { program, home }),
        asked: Mutex::default(),
    });
    let hub = source.hub.clone();
    hub.set_visible(true);
    let asks = hub.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let (hub, starts) = (asks.clone(), starts.clone());
            std::thread::spawn(move || tell(&act(&hub, &starts, &line)));
        }
        // Whoever reads this has gone.
        std::process::exit(0);
    });
    let mut last = Value::Null;
    loop {
        let now = said(&hub);
        if now != last {
            tell(&json!({ "at": hub.now_ms(), "said": now }));
            last = now;
        }
        if hub.updates().recv_blocking().is_err() {
            return ExitCode::SUCCESS;
        }
    }
}

fn tell(line: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// The doze that starts stacks, and the question each start led to, by stack.
struct Starts {
    cli: Option<Cli>,
    asked: Mutex<HashMap<String, Dialog>>,
}

impl Starts {
    /// `up`, or `yes` to the question before it, as the stack's page does them.
    #[allow(
        clippy::disallowed_methods,
        reason = "`doze-app say`, which draws nothing"
    )]
    fn act(&self, hub: &Hub, yes: bool, name: &str) -> Result<Value, String> {
        let cli = self.cli.as_ref().ok_or("no --doze to start it with")?;
        let stacks = hub.stacks();
        let st = stacks
            .iter()
            .find(|s| s.name == name)
            .ok_or("no such stack")?;
        let mut asked = self.asked.lock().map_err(|e| e.to_string())?;
        let action = if yes {
            let d = asked.remove(name).ok_or("it was not asked")?;
            let b = d.buttons.first().ok_or("no button")?;
            let a = StackAction::parse(&b.verb, &b.targets).ok_or("no such action")?;
            a.having_shown(&d.shown, &d.left)
        } else {
            StackAction::UpLast
        };
        let mut without = Vec::new();
        let dir = std::path::Path::new(&st.dir);
        let Err(f) = cli.stack(&action, (name, dir, &st.key), &mut without) else {
            return Ok(json!({ "without": without }));
        };
        let d = if let Some(old) = f.old_folder {
            let (old, action) = *old;
            doze_desk::act::old_folder_dialog(name, &old, &action)
        } else if let Some(leaves) = f.leaves {
            let (leaves, action) = *leaves;
            doze_desk::act::leaves_dialog(name, &leaves, &action)
        } else {
            let (differs, action) = *f.differs.ok_or(f.problem)?;
            shared::differs_dialog(st, &differs, &[], &action)
        };
        let says: Vec<String> = (d.facts.iter())
            .map(|f| f.spans.iter().map(|s| s.text.as_str()).collect::<String>())
            .collect();
        let said = json!({ "question": d.title, "says": says, "without": without });
        asked.insert(name.to_owned(), d);
        Ok(said)
    }
}

/// `word name`: the question its button asks is answered with yes, by the names it says.
fn act(hub: &Hub, starts: &Starts, line: &str) -> Value {
    let from = Instant::now();
    let done = || -> Result<Value, String> {
        let (word, name) = line.split_once(' ').ok_or("an act and a name")?;
        if matches!(word, "up" | "yes") {
            return starts.act(hub, word == "yes", name);
        }
        let act = SharedAct::of(word).ok_or("no such act")?;
        let key = shared::key(name);
        let mut asked = Value::Null;
        let mut agreed = Agreed::default();
        if matches!(act, SharedAct::Reset | SharedAct::Delete) {
            let plan = hub.shared_reset_plan(&key).map_err(|e| e.to_string())?;
            let all = hub.shared();
            let s = shared::find(&all, &key).ok_or("it is gone")?;
            let d = match act {
                SharedAct::Reset => shared::reset_dialog(s, &plan),
                _ => {
                    // The question before it, answered with yes too.
                    agreed.lets_go =
                        shared::let_go_dialog(s, None).map_or_else(Vec::new, |_| s.unwritten());
                    shared::delete_dialog(s, &plan, &agreed.lets_go)
                }
            };
            if !d.needed {
                return Err(format!("{} is not asked: it is in use", d.title));
            }
            agreed.loses = d.agreed.clone().unwrap_or_default();
            asked = json!({ "title": d.title, "lets_go": agreed.lets_go, "agreed": d.agreed, "command": d.command });
        }
        let did = hub
            .shared_act(&key, act, &agreed)
            .map_err(|e| e.to_string())?;
        Ok(json!({ "asked": asked, "did": did }))
    };
    let done = done();
    json!({ "act": line, "took": u64::try_from(from.elapsed().as_millis()).unwrap_or(0),
        "ok": done.as_ref().ok(), "error": done.as_ref().err() })
}

fn said(hub: &Hub) -> Value {
    let now = hub.now();
    let all = hub.shared();
    let shared: Vec<Value> = all.iter().map(|s| of_shared(s, now)).collect();
    let stacks: Vec<Value> = hub.stacks().iter().map(|st| of_stack(st, now)).collect();
    let engine = hub.engine();
    let ms = hub.now_ms();
    let by = (None, order::Sort::default());
    let mut list = order::arrange(containers(&engine, true, ms), &engine, by, ms);
    shared::lead(&mut list, &all, &engine, by, now);
    let groups: Vec<Value> = list
        .groups
        .iter()
        .map(|g| json!({ "title": g.title, "rows": g.rows.iter().map(|r| &r.name).collect::<Vec<_>>() }))
        .collect();
    json!({ "shared": shared, "stacks": stacks, "list": groups, "counts": Census::of(&engine).counts() })
}

fn of_shared(s: &shared::Shared, now: std::time::SystemTime) -> Value {
    let p = shared::page(s, now, None);
    json!({
        "name": s.name, "word": p.look.word, "why": p.why.title, "pill": p.why.pill, "conns": p.conns.0,
        "address": p.connect.address, "recorded": s.recorded,
        "used_by": s.users.iter().map(|u| json!({ "stack": u.stack, "runs": u.running, "unwritten": u.unwritten })).collect::<Vec<_>>(),
        "verbs": p.verbs.iter().chain(&p.menu).map(|v| v.word()).collect::<Vec<_>>(),
    })
}

fn of_stack(st: &doze_desk::StackView, now: std::time::SystemTime) -> Value {
    let snap = st.words();
    let all: Vec<Value> = st
        .instances
        .iter()
        .filter_map(|v| {
            let w = snap.find(&v.name)?;
            Some(
                json!({ "name": v.name, "shared": v.shared, "word": words::look(w).word(),
                "why": words::because(w, &snap, now) }),
            )
        })
        .collect();
    json!({ "name": st.name, "runs": st.running, "services": all })
}
