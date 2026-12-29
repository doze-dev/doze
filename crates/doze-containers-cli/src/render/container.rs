//! The `Container` kind and the list.

use crate::out::{Render, doc, list, object, rfc3339, short_id};
use crate::paint::Paint;
use crate::render::terminal_list;
use crate::table::{self, Give};
use doze_containers_client::control::{ContainerPhase, EngineView, Sleep};
use doze_containers_view::Container;
use doze_containers_view::Here;
use doze_containers_view::container::{self, HEADER, Row, Under};
use doze_containers_view::docker::Docker;
use doze_containers_view::{Invocation, Os, address, restarting};
use serde_json::{Value, json};

/// One container as a `Container` document; `here`: how far a name gets on this machine. `address` is what
/// the list shows (docs/addresses.md), `url` the web address with its scheme, `addresses` every port at
/// its name, `published` each published port with a fixed host side (a port the engine picked is left out).
pub(crate) fn container_doc(c: &Container, here: Here) -> Value {
    let published: Vec<Value> = container::ports(c)
        .iter()
        .filter(|p| p.host.is_some())
        .map(|p| object(json!({"host": p.host, "container": p.container, "proto": p.proto})))
        .collect();
    let reached = address::of(c, here);
    let addresses: Vec<String> = reached
        .iter()
        .flat_map(|a| std::iter::once(a.shown.clone()).chain(a.more.iter().cloned()))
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
            "state": container::state(c),
            "dockerState": match restarting::is(c) {
                true => "restarting",
                false => container::docker_state(c.phase),
            },
            "exitCode": (c.phase == ContainerPhase::Exited).then_some(c.exit_code).flatten(),
            "health": c.health,
            // What it is part of, a Compose project or a stack. `project` held the stack alone; it stays for one
            // release for whatever reads it.
            "partOf": part_of(c),
            "project": c.owner.stack(),
            "hostname": c.hostname,
            "address": reached.as_ref().map(|a| a.shown.clone()),
            "url": reached.as_ref().filter(|a| a.web).map(|a| a.copy.clone()),
            "addresses": addresses,
            "published": published,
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

/// `{"kind": "compose", "name": "shop"}`, `{"kind": "stack", …}`; nothing for a container on its own.
fn part_of(c: &Container) -> Option<Value> {
    match container::GroupKind::of(c) {
        container::GroupKind::OnTheirOwn => None,
        container::GroupKind::Compose(name) => Some(json!({"kind": "compose", "name": name})),
        container::GroupKind::Stack(name) => Some(json!({"kind": "stack", "name": name})),
    }
}

/// What the list gives up in a narrow window, first to last: the name and the state stay.
const GIVES: [Give; 9] = [
    Give::Cut("NAME", 32),
    Give::Cut("IMAGE", 24),
    Give::Drop("PART OF"),
    Give::Drop("IN STATE"),
    Give::Cut("NAME", 24),
    Give::Cut("IMAGE", 16),
    Give::Drop("MEM"),
    Give::Drop("IMAGE"),
    Give::Cut("NAME", 16),
];

/// The list.
pub(crate) struct Listing {
    pub items: Vec<Container>,
    /// Exited and created containers left out (no `-a`).
    pub hidden: usize,
    pub failed: usize,
    pub now_ms: u64,
    pub engine: Option<EngineView>,
    pub docker: Option<Docker>,
    /// What is said of single containers under the list: one that keeps failing, one that projects share and nobody can
    /// use now, each with why.
    pub said: Vec<doze_containers_view::Line>,
    pub inv: Invocation,
    /// How far a name gets on this machine.
    pub here: Here,
    /// Standard output is a colour terminal: the list is drawn for eyes (`terminal_list.rs`).
    pub styled: bool,
}

impl Render for Listing {
    fn human(&self, p: Paint) -> String {
        if self.items.is_empty() {
            return String::new();
        }
        if self.styled {
            return terminal_list::draw(&self.items, self.now_ms, self.here, p);
        }
        let rows: Vec<_> = self
            .items
            .iter()
            .map(|c| Row::of(c, self.now_ms, self.here).cells())
            .collect();
        format!("{}\n", table::draw(&HEADER, &rows, p, &GIVES))
    }

    fn notes(&self, p: Paint) -> String {
        let under = Under {
            engine: self.engine.as_ref(),
            docker: self.docker.as_ref(),
            hidden: self.hidden,
            failed: self.failed,
            now_ms: self.now_ms,
            os: Os::here(),
            inv: &self.inv,
        };
        let lines = container::under(&self.items, &under);
        // The headline has said the counts already.
        let said = usize::from(self.styled && !self.items.is_empty());
        let lines = lines.get(said..).unwrap_or_default();
        let lines = match p.width.filter(|_| self.styled) {
            Some(width) => p.block(&terminal_list::notes(lines, width)),
            None => p.block(lines),
        };
        lines + &p.block(&self.said)
    }

    fn ids(&self) -> Vec<String> {
        self.items.iter().map(|c| short_id(&c.id)).collect()
    }

    fn doc(&self) -> Value {
        list(
            self.items
                .iter()
                .map(|c| container_doc(c, self.here))
                .collect(),
        )
    }
}
