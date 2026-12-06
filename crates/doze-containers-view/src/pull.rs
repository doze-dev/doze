//! A pull as it is said while it runs (storyboard moves-05): the engine reports layers, not bytes in flight, so
//! no percentage is shown. The engine's pull event does not name the image until it is ready, so the line says
//! "an image" until then; and with nothing to tell two pulls apart, one line follows whichever reports.

use crate::format::bytes;
use crate::text::Mark;
use doze_containers_proto::control::PullProgress;
use doze_display::Look;

/// A pull in flight, folded from its events.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pull {
    /// Layers in the image, once the manifest is known.
    pub layers: u32,
    /// The layers that are done or were cached, by digest.
    pub done: Vec<String>,
    /// The layers being converted (the engine making its own read-only layer), by digest.
    pub converting: Vec<String>,
    /// The image, once ready: its first name and what it holds.
    pub ready: Option<(String, u64)>,
}

impl Pull {
    /// The pull after `step`. A `resolved` step starts a new pull.
    pub fn apply(&mut self, step: &PullProgress) {
        match step {
            PullProgress::Resolved { layers, .. } => {
                *self = Pull {
                    layers: *layers,
                    ..Pull::default()
                };
            }
            PullProgress::Layer { digest, state, .. } => {
                let d = digest.to_string();
                self.converting.retain(|x| *x != d);
                match state.as_str() {
                    "cached" | "done" => {
                        if !self.done.contains(&d) {
                            self.done.push(d);
                        }
                    }
                    "converting" => self.converting.push(d),
                    _ => {}
                }
            }
            PullProgress::Ready(image) => {
                let name = image
                    .references
                    .first()
                    .cloned()
                    .unwrap_or_else(|| image.digest.to_string().chars().take(19).collect());
                self.ready = Some((name, image.unique_bytes + image.shared_bytes));
            }
        }
    }

    /// Whether the image is ready.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.ready.is_some()
    }

    /// The mark: on its way, then well.
    #[must_use]
    pub fn mark(&self) -> Mark {
        let look = if self.is_ready() {
            Look::Awake
        } else {
            Look::Waking
        };
        Mark {
            glyph: look.glyph(),
            tone: look.tone(),
        }
    }

    /// `pulling an image · finding it`, `pulling an image · 2 of 6 layers`, `pulling an image · 6 of 6,
    /// converting`, `redis:8 ready · 41 MB`.
    #[must_use]
    pub fn line(&self) -> String {
        if let Some((name, held)) = &self.ready {
            return format!("{name} ready · {}", bytes(*held));
        }
        if self.layers == 0 || (self.done.is_empty() && self.converting.is_empty()) {
            return "pulling an image · finding it".to_owned();
        }
        let n = self.done.len();
        if self.converting.is_empty() {
            format!("pulling an image · {n} of {} layers", self.layers)
        } else {
            format!(
                "pulling an image · {} of {}, converting",
                n + self.converting.len(),
                self.layers
            )
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
    use super::*;
    use serde_json::json;

    fn layer(n: u8, state: &str) -> PullProgress {
        serde_json::from_value(json!({
            "step": "layer", "state": state,
            "digest": format!("sha256:{}", format!("{n:02x}").repeat(32)),
        }))
        .unwrap()
    }

    /// Storyboard moves-05, frame by frame.
    #[test]
    fn a_pull_says_its_layers_then_that_it_converts_then_what_arrived() {
        let mut p = Pull::default();
        assert_eq!(p.line(), "pulling an image · finding it");
        p.apply(&PullProgress::Resolved {
            layers: 6,
            bytes: 43_000_000,
        });
        assert_eq!(p.line(), "pulling an image · finding it");
        assert_eq!(p.mark().glyph, "◌");
        p.apply(&layer(1, "cached"));
        p.apply(&layer(2, "fetching"));
        p.apply(&layer(2, "done"));
        p.apply(&layer(2, "done"));
        assert_eq!(p.line(), "pulling an image · 2 of 6 layers");
        for n in 3..=5 {
            p.apply(&layer(n, "done"));
        }
        p.apply(&layer(6, "converting"));
        assert_eq!(p.line(), "pulling an image · 6 of 6, converting");
        p.apply(&layer(6, "done"));
        assert_eq!(p.line(), "pulling an image · 6 of 6 layers");
        p.apply(&PullProgress::Ready(
            serde_json::from_value(json!({
                "digest": format!("sha256:{}", "ab".repeat(32)), "references": ["redis:8"],
                "platform": {"os": "linux", "architecture": "arm64"},
                "unique_bytes": 41u64 << 20, "shared_bytes": 0, "pulled_ms": 1,
            }))
            .unwrap(),
        ));
        assert_eq!(p.line(), "redis:8 ready · 41 MB");
        assert!(p.is_ready());
        assert_eq!(p.mark().glyph, "●");
        // The next pull starts over.
        p.apply(&PullProgress::Resolved {
            layers: 2,
            bytes: 1,
        });
        assert!(!p.is_ready());
        assert_eq!(p.line(), "pulling an image · finding it");
    }
}
