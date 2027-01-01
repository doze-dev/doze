//! The `Engine` kind: `status` (and its `--watch`), `start`, `stop`, `sleep`, `wake`.

use super::socket::docker_doc;
use crate::out::{Render, doc, object, rfc3339};
use crate::paint::Paint;
use doze_containers_client::control::{DiskView, EngineView, WakeView};
use doze_containers_view::Container;
use doze_containers_view::docker::Docker;
use doze_containers_view::engine::{self, Did, Status};
use doze_containers_view::{Invocation, Line, Os, disk, needs, wake};
use serde_json::{Value, json};

/// The engine as `status` shows it, or as a verb left it.
pub(crate) struct Engine {
    pub view: EngineView,
    /// Now, in milliseconds since the epoch (a test's clock stands still).
    pub now_ms: u64,
    pub disk: Option<DiskView>,
    pub docker: Option<Docker>,
    pub containers: Vec<Container>,
    /// What a verb did, when this is a verb's result.
    pub did: Option<Did>,
    pub took_ms: Option<u64>,
    pub stopped: Vec<String>,
    pub inv: Invocation,
}

impl Engine {
    pub(crate) fn status(view: EngineView, now_ms: u64, inv: Invocation) -> Engine {
        Engine {
            view,
            now_ms,
            disk: None,
            docker: None,
            containers: Vec::new(),
            did: None,
            took_ms: None,
            stopped: Vec::new(),
            inv,
        }
    }

    /// A wake seen go by on the stream while watching: kept where the engine keeps it (the VM's on the engine
    /// view, a container's on its view), so it is shown by the same rule as one read later.
    pub(crate) fn saw(&mut self, w: WakeView, container: Option<&str>) {
        match container {
            // The VM's part of a container's wake: the whole wait follows, and is the one said.
            None if wake::pending(&w) => {}
            None => self.view.last_wake = Some(w),
            Some(id) => {
                if let Some(c) = self
                    .containers
                    .iter_mut()
                    .find(|c| c.id == id || c.name == id)
                {
                    c.last_wake = Some(w);
                }
            }
        }
    }

    /// The last wake, as the list says it too.
    fn last(&self) -> Option<wake::Shown<'_>> {
        wake::latest(self.view.last_wake.as_ref(), &self.containers)
    }

    fn keyed(lines: &[(&str, Line)], p: Paint) -> String {
        lines
            .iter()
            .map(|(k, l)| format!("  {} {}\n", p.dim(&format!("{k:<8}")), p.line(l)))
            .collect()
    }
}

fn wake_doc(shown: &wake::Shown<'_>, containers: &[Container], inv: &Invocation) -> Value {
    let (w, woken) = (shown.wake, shown.woken);
    let stages: Vec<Value> = w
        .stages
        .iter()
        .map(|(name, ms)| json!({"name": name, "ms": ms}))
        .collect();
    object(json!({
        "at": rfc3339(w.at_ms),
        "cause": w.cause,
        "for": wake::said(w, woken, containers, inv),
        "container": woken.map(|c| c.name.clone()),
        "tookMs": w.took_ms,
        "engineMs": shown.engine_ms(),
        "containerMs": shown.container_ms(),
        "stages": stages,
    }))
}

impl Render for Engine {
    fn human(&self, p: Paint) -> String {
        let v = &self.view;
        if let Some(did) = self.did {
            let said = engine::did_line(v, did, self.took_ms, &self.stopped);
            let lines = [
                ("engine", engine::line(v, self.now_ms)),
                ("version", Line::of(v.version.clone())),
            ];
            return format!("  {}\n{}", p.line(&said), Self::keyed(&lines, p));
        }
        let lines = engine::status(&Status {
            view: v,
            now_ms: self.now_ms,
            disk: self.disk.as_ref(),
            docker: self.docker.as_ref(),
            last: self.last(),
            containers: &self.containers,
            os: Os::here(),
            inv: &self.inv,
        });
        Self::keyed(&lines, p)
    }

    fn notes(&self, p: Paint) -> String {
        if self.did.is_some() {
            return String::new();
        }
        engine::status_next(self.docker.as_ref())
            .map(|l| format!("  {}\n", p.line(&l)))
            .unwrap_or_default()
    }

    fn doc(&self) -> Value {
        let v = &self.view;
        let problem = v.problem.as_ref().map(|f| {
            object(json!({
                "code": serde_json::to_value(f.code).unwrap_or(Value::Null),
                "message": f.message,
                "fix": f.hint,
            }))
        });
        let reclaim = v.last_reclaim.map(|r| {
            json!({
                "at": rfc3339(r.at_ms),
                "beforeBytes": r.before_bytes,
                "afterBytes": r.after_bytes,
                "tookMs": r.took_ms,
                "underLoad": r.under_load,
            })
        });
        let stopped = (!self.stopped.is_empty()).then(|| self.stopped.clone());
        let needs_you: Vec<Value> = needs::beside_the_state(v, &self.containers)
            .iter()
            .map(|i| {
                object(json!({
                    "message": i.said(),
                    "fix": i.way_on(&self.inv).map(|l| l.plain()),
                    "since": rfc3339(i.since_ms),
                }))
            })
            .collect();
        let needs_you = (!needs_you.is_empty()).then_some(needs_you);
        doc(
            "Engine",
            object(json!({
                "state": engine::state_word(v.vm),
                "step": engine::failed_step(v).or(v.step.as_deref()),
                "problem": problem,
                "needsYou": needs_you,
                "footprintBytes": v.footprint_bytes,
                "warmBytes": v.warm_bytes,
                "daemonBytes": v.daemon_bytes,
                "running": v.running,
                "sleepsAt": v.sleeps_at_ms.map(rfc3339),
                "stateSince": v.since_ms.map(rfc3339),
                "wakesInMs": v.wakes_in_ms,
                "connectWakesInMs": v.connect_wakes_in_ms,
                "lastWake": self
                    .last()
                    .map(|s| wake_doc(&s, &self.containers, &self.inv)),
                "lastReclaim": reclaim,
                "version": v.version,
                "disk": self.disk.map(|d| json!({
                    "totalBytes": disk::total(&d),
                    "reclaimableBytes": d.reclaimable_bytes,
                })),
                "docker": self.docker.as_ref().map(docker_doc),
                "did": self.did.map(Did::words),
                "tookMs": self.took_ms,
                "stopped": stopped,
            })),
        )
    }
}
