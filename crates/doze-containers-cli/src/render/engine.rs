//! The `Engine` kind: `status` (and its `--watch`), `start`, `stop`, `sleep`, `wake`.

use super::socket::docker_doc;
use crate::out::{Render, doc, object, rfc3339};
use crate::paint::Paint;
use doze_containers_client::control::{ContainerView, DiskView, EngineView, WakeView};
use doze_containers_view::docker::Docker;
use doze_containers_view::engine::{self, Did, Status};
use doze_containers_view::{Invocation, Line, Os, disk, wake};
use serde_json::{Value, json};

/// The engine as `status` shows it, or as a verb left it.
pub(crate) struct Engine {
    pub view: EngineView,
    /// Now, in milliseconds since the epoch (a test's clock stands still).
    pub now_ms: u64,
    pub disk: Option<DiskView>,
    pub docker: Option<Docker>,
    /// A wake seen go by on the stream while watching, with the container it names; else the VM's kept one is
    /// said.
    pub seen: Option<(WakeView, Option<String>)>,
    pub containers: Vec<ContainerView>,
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
            seen: None,
            containers: Vec::new(),
            did: None,
            took_ms: None,
            stopped: Vec::new(),
            inv,
        }
    }

    /// The last wake and, when it is a container's own, the container.
    fn last(&self) -> Option<(&WakeView, Option<&ContainerView>)> {
        match &self.seen {
            Some((w, who)) => {
                let woken = who.as_ref().and_then(|id| {
                    self.containers
                        .iter()
                        .find(|c| c.id == *id || c.name == *id)
                });
                Some((w, woken))
            }
            None => self.view.last_wake.as_ref().map(|w| (w, None)),
        }
    }

    fn keyed(lines: &[(&str, Line)], p: Paint) -> String {
        lines
            .iter()
            .map(|(k, l)| format!("  {} {}\n", p.dim(&format!("{k:<8}")), p.line(l)))
            .collect()
    }
}

fn wake_doc(
    w: &WakeView,
    woken: Option<&ContainerView>,
    containers: &[ContainerView],
    inv: &Invocation,
) -> Value {
    let stages: Vec<Value> = w
        .stages
        .iter()
        .map(|(name, ms)| json!({"name": name, "ms": ms}))
        .collect();
    object(json!({
        "at": rfc3339(w.at_ms),
        "cause": w.cause,
        "for": wake::cause(&w.cause, woken, containers, inv),
        "container": woken.map(|c| c.name.clone()),
        "tookMs": w.took_ms,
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
        doc(
            "Engine",
            object(json!({
                "state": engine::state_word(v.vm),
                "step": v.step,
                "problem": problem,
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
                    .map(|(w, woken)| wake_doc(w, woken, &self.containers, &self.inv)),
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
