//! `doze-app said --home PATH`: what the screens say of the shared containers, without a window: the app's own hub and its
//! keeper on a real doze home, read through the models the pages are drawn from. One line of JSON whenever that changes,
//! with the time; a line on stdin is an act (`sleep postgres-18`, `reset analytics`), done as its button does it. For the
//! proof that the screens and the commands say the same (`tools/machine-test/shared-screens.ts`).

use std::io::{BufRead as _, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use doze_containers_view::shared::Agreed;
use doze_desk::Hub;
use doze_desk::containers::{Census, containers, order};
use doze_desk::shared::{self, SharedAct};
use doze_display as words;
use serde_json::{Value, json};

pub(crate) fn run(home: PathBuf) -> ExitCode {
    let source = crate::source::Source::live(home, None);
    let hub = source.hub.clone();
    hub.set_visible(true);
    let asks = hub.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let hub = asks.clone();
            std::thread::spawn(move || tell(&act(&hub, &line)));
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

/// `word name`: the question its button asks is answered with yes, by the names it says.
fn act(hub: &Hub, line: &str) -> Value {
    let from = Instant::now();
    let done = || -> Result<Value, String> {
        let (word, name) = line.split_once(' ').ok_or("an act and a name")?;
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
