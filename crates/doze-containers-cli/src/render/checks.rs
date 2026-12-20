//! The `Checks` kind: `doctor`.

use crate::out::{Render, doc, object};
use crate::paint::Paint;
use doze_containers_view::doctor::{self, Check};
use doze_containers_view::matrix;
use serde_json::{Value, json};

pub(crate) struct Checks(pub Vec<Check>);

impl Render for Checks {
    fn human(&self, p: Paint) -> String {
        // The block's own two spaces are beside what is wrapped.
        let columns = p.width.map_or(usize::MAX, |w| w.saturating_sub(2));
        let mut out = p.block(&doctor::lines_in(&self.0, columns));
        if let (Some(line), _) = doctor::verdict(&self.0) {
            out.push_str(&p.block(&[line]));
        }
        out
    }

    fn doc(&self) -> Value {
        let items: Vec<Value> = self
            .0
            .iter()
            .map(|c| {
                object(json!({
                    "name": c.name,
                    "state": c.state.word(),
                    "ok": c.ok(),
                    "detail": c.whole(),
                    "fix": c.fix,
                }))
            })
            .collect();
        doc(
            "Checks",
            json!({"ok": self.0.iter().all(Check::ok), "checks": items}),
        )
    }
}

/// `doctor --docker` (storyboard docker-01): what works with a stock docker CLI, as the docs' table says it.
pub(crate) struct Matrix;

impl Render for Matrix {
    fn human(&self, p: Paint) -> String {
        p.block(&matrix::lines())
    }

    fn doc(&self) -> Value {
        let rows: Vec<Value> = matrix::ROWS
            .iter()
            .map(|r| {
                let mark = match r.mark {
                    matrix::Mark::Works => "works",
                    matrix::Mark::NotChecked => "not-checked",
                    matrix::Mark::Refused => "refused",
                };
                json!({"what": r.what, "mark": mark, "checked": r.note})
            })
            .collect();
        doc("DockerMatrix", json!({"rows": rows}))
    }
}
