//! Code that a `watch` pattern matches and that no save restarts the app for: it is in a folder that says of itself that it
//! is a cache. Such a folder is left alone without a word when it is one, so `doze lint` says it of one that has what the
//! pattern asks for. For `doze lint` alone, as a pattern may have a large folder walked.

use crate::model::Config;
use doze_engine::tasks::inputs;
use doze_order::Order;
use std::path::Path;

/// A warning for each such folder of an enabled app or service.
#[must_use]
pub fn warnings(cfg: &Config) -> Vec<String> {
    let mut out = Vec::new();
    for i in cfg.instances.iter().filter(|i| i.enabled) {
        let Some(c) = i.command().filter(|c| !c.task) else {
            continue;
        };
        let place = cfg.place(&i.name);
        let place = place.map_or_else(|| cfg.path.clone(), |at| at.to_string());
        for p in &c.watch {
            for folder in inputs::left_alone(Path::new(&c.dir), p) {
                let said = format!(
                    "{place}: {}: watch {p:?} leaves {} alone, for its CACHEDIR.TAG says that it is a cache; name the folder in a pattern of its own if a save there is to restart it",
                    i.title(),
                    folder.display()
                );
                out.push(i.shown.owned(said));
            }
        }
    }
    out.order();
    out
}
