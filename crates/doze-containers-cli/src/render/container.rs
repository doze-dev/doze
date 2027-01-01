//! The `Container` kind and the list.

use crate::out::{Render, list, short_id};
use crate::paint::Paint;
use crate::render::terminal_list;
use crate::table::{self, Give};
use doze_containers_client::control::EngineView;
use doze_containers_view::Container;
use doze_containers_view::Here;
use doze_containers_view::container::{self, HEADER, Row, Under};
use doze_containers_view::docker::Docker;
use doze_containers_view::{Invocation, Os, document};
use serde_json::Value;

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
                .map(|c| document::container(c, self.here))
                .collect(),
        )
    }
}
