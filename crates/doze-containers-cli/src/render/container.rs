//! The `Container` kind and the list.

use crate::out::{Render, doc, list, object, rfc3339};
use crate::paint::Paint;
use crate::table;
use doze_containers_client::control::{ContainerPhase, ContainerView, EngineView, Sleep};
use doze_containers_view::container::{self, HEADER, Row, Under};
use doze_containers_view::docker::Docker;
use doze_containers_view::{Invocation, Os};
use serde_json::{Value, json};

/// One container as a `Container` document.
pub(crate) fn container_doc(c: &ContainerView) -> Value {
    let ports: Vec<Value> = container::ports(c)
        .iter()
        .map(|p| object(json!({"host": p.host, "container": p.container, "proto": p.proto})))
        .collect();
    let sleep = match c.sleep {
        Sleep::Default => json!({"mode": "default"}),
        Sleep::Never => json!({"mode": "never"}),
        Sleep::After(s) => json!({"mode": "after", "afterMs": u64::from(s) * 1000}),
    };
    doc(
        "Container",
        object(json!({
            "id": c.id,
            "name": c.name,
            "image": c.image,
            "imageDigest": c.image_digest.to_string(),
            "state": container::state_word(c.phase),
            "dockerState": container::docker_state(c.phase),
            "exitCode": (c.phase == ContainerPhase::Exited).then_some(c.exit_code).flatten(),
            "health": c.health,
            "project": c.stack,
            "hostname": c.hostname,
            "ports": ports,
            "sleep": sleep,
            "createdAt": rfc3339(c.created_ms),
            "startedAt": c.started_ms.map(rfc3339),
            "sleptAt": c.slept_at_ms.map(rfc3339),
            "lastMemoryBytes": c.last_memory_bytes,
            "memoryBytes": c.memory_bytes,
            "lastWake": c.last_wake.as_ref().map(|w| json!({
                "at": rfc3339(w.at_ms),
                "cause": w.cause,
                "tookMs": w.took_ms,
            })),
            "wakes": c.wakes,
        })),
    )
}

/// The list.
pub(crate) struct Listing {
    pub items: Vec<ContainerView>,
    /// Exited and created containers left out (no `-a`).
    pub hidden: usize,
    pub now_ms: u64,
    pub engine: Option<EngineView>,
    pub docker: Option<Docker>,
    pub inv: Invocation,
}

impl Render for Listing {
    fn human(&self, p: Paint) -> String {
        if self.items.is_empty() {
            return String::new();
        }
        let rows: Vec<_> = self
            .items
            .iter()
            .map(|c| Row::of(c, self.now_ms).cells())
            .collect();
        format!("{}\n", table::draw(&HEADER, &rows, p))
    }

    fn notes(&self, p: Paint) -> String {
        let under = Under {
            engine: self.engine.as_ref(),
            docker: self.docker.as_ref(),
            hidden: self.hidden,
            now_ms: self.now_ms,
            os: Os::here(),
            inv: &self.inv,
        };
        p.block(&container::under(&self.items, &under))
    }

    fn doc(&self) -> Value {
        list(self.items.iter().map(container_doc).collect())
    }
}
