//! A pull as it is said while it runs (storyboard moves-05): the engine reports layers, not bytes in flight, so
//! no percentage is shown. The pull is named when the engine says what was asked for (the `resolved` step's
//! `reference`); from an engine that does not, the line says "an image" until it is ready. With nothing to tell
//! two pulls apart, one line follows whichever reports.

use crate::format::{bytes, count};
use crate::text::Mark;
use doze_containers_proto::control::PullProgress;
use doze_display::{Look, Tone};

/// A pull in flight, folded from its events.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pull {
    /// The image as it was asked for, when the engine says.
    pub reference: Option<String>,
    /// Layers in the image, once the manifest is known.
    pub layers: u32,
    /// Its size, as the manifest has it.
    pub bytes: u64,
    /// The layers that are done or were cached, by digest.
    pub done: Vec<String>,
    /// The layers being converted (the engine making its own read-only layer), by digest.
    pub converting: Vec<String>,
    /// The image, once ready: its first name and what it holds.
    pub ready: Option<(String, u64)>,
    /// Every layer the engine has spoken of, in the order it first did, with its last state (`cached`,
    /// `fetching`, `converting`, `done`): the list a surface with room shows under the line.
    pub seen: Vec<(String, String)>,
}

/// One layer of a pull, as the list under its line says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerRow {
    /// The digest's first twelve digits, or how many layers have not been spoken of yet (`2 more`).
    pub what: String,
    /// `cached`, `fetching`, `converting`, `done`, `waiting`.
    pub state: String,
    /// Nothing is happening to it (cached or waiting), it is on its way, or it is done.
    pub tone: Tone,
}

impl Pull {
    /// The pull after `step`. A `resolved` step starts a new pull.
    pub fn apply(&mut self, step: &PullProgress) {
        match step {
            PullProgress::Resolved {
                layers,
                bytes,
                reference,
            } => {
                *self = Pull {
                    reference: reference.clone(),
                    layers: *layers,
                    bytes: *bytes,
                    ..Pull::default()
                };
            }
            PullProgress::Layer { digest, state, .. } => {
                let d = digest.to_string();
                match self.seen.iter_mut().find(|(seen, _)| *seen == d) {
                    Some(known) => known.1.clone_from(state),
                    None => self.seen.push((d.clone(), state.clone())),
                }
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

    /// The layers, one a row: each the engine has spoken of with its state, then how many it has not yet.
    #[must_use]
    pub fn layers(&self) -> Vec<LayerRow> {
        let mut out: Vec<LayerRow> = self
            .seen
            .iter()
            .map(|(digest, state)| LayerRow {
                what: digest
                    .split_once(':')
                    .map_or(digest.as_str(), |(_, hex)| hex)
                    .chars()
                    .take(12)
                    .collect(),
                state: state.clone(),
                tone: match state.as_str() {
                    "done" => Tone::Good,
                    "cached" => Tone::Dim,
                    _ => Tone::Cool,
                },
            })
            .collect();
        let known = u32::try_from(self.seen.len()).unwrap_or(u32::MAX);
        let waiting = self.layers.saturating_sub(known);
        if waiting > 0 {
            out.push(LayerRow {
                what: format!("{waiting} more"),
                state: "waiting".to_owned(),
                tone: Tone::Dim,
            });
        }
        out
    }

    /// `pulling an image · finding it`, `pulling an image · 2 of 6 layers`, `pulling an image · 6 of 6,
    /// converting`, `redis:8 ready · 41 MB`.
    #[must_use]
    pub fn line(&self) -> String {
        if let Some((name, held)) = &self.ready {
            return format!("{name} ready · {}", bytes(*held));
        }
        let what = self.reference.as_deref().unwrap_or("an image");
        if self.layers == 0 {
            return format!("pulling {what} · finding it");
        }
        if self.done.is_empty() && self.converting.is_empty() {
            // One large layer is most of a download: said by its size, which the manifest gives.
            let layers = count(self.layers as usize, "layer", "layers");
            return format!(
                "pulling {what} · downloading {layers}, {}",
                bytes(self.bytes)
            );
        }
        let n = self.done.len();
        if self.converting.is_empty() {
            format!("pulling {what} · {n} of {} layers", self.layers)
        } else {
            format!(
                "pulling {what} · {} of {}, converting",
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
            reference: None,
        });
        assert_eq!(p.line(), "pulling an image · downloading 6 layers, 41 MB");
        assert_eq!(p.mark().glyph, "◌");
        p.apply(&layer(1, "cached"));
        p.apply(&layer(2, "fetching"));
        p.apply(&layer(2, "done"));
        p.apply(&layer(2, "done"));
        assert_eq!(p.line(), "pulling an image · 2 of 6 layers");
        p.apply(&layer(3, "fetching"));
        // The list under the line (storyboard tui-11): each layer spoken of, then the ones still to come.
        let rows: Vec<(String, String, Tone)> = p
            .layers()
            .into_iter()
            .map(|r| (r.what, r.state, r.tone))
            .collect();
        let row = |what: &str, state: &str, tone| (what.to_owned(), state.to_owned(), tone);
        assert_eq!(
            rows,
            [
                row("010101010101", "cached", Tone::Dim),
                row("020202020202", "done", Tone::Good),
                row("030303030303", "fetching", Tone::Cool),
                row("3 more", "waiting", Tone::Dim),
            ]
        );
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
            reference: Some("redis:8".to_owned()),
        });
        assert!(!p.is_ready());
        // An engine that says what was asked for has the pull named from its first step.
        assert_eq!(p.line(), "pulling redis:8 · downloading 2 layers, 1 B");
        p.apply(&layer(1, "done"));
        assert_eq!(p.line(), "pulling redis:8 · 1 of 2 layers");
    }
}
