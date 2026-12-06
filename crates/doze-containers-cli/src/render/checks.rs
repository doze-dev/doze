//! The `Checks` kind: `doctor`.

use crate::out::{Render, doc, object};
use crate::paint::Paint;
use doze_containers_view::doctor::{self, Check};
use serde_json::{Value, json};

pub(crate) struct Checks(pub Vec<Check>);

impl Render for Checks {
    fn human(&self, p: Paint) -> String {
        let mut out = p.block(&doctor::lines(&self.0));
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
