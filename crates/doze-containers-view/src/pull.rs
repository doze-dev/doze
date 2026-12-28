//! A pull as it is said while it runs (storyboard moves-05): how much of it is here, from an engine that counts the
//! bytes as they come; from an older one, how many of its layers. The pull is named when the engine says what was asked for (the `resolved` step's
//! `reference`); from an engine that does not, the line says "an image" until it is ready. With nothing to tell
//! two pulls apart, one line follows whichever reports.

use crate::format::{bytes, bytes_of, count};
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
    /// `fetching`, `fetched`, `converting`, `done`): the list a surface with room shows under the line.
    pub seen: Vec<(String, String)>,
    /// The bytes last said of each layer of `seen`.
    held: Vec<u64>,
    /// Whether those bytes are what is here (see [`counts`]).
    counted: bool,
}

/// Whether `state` with `done_bytes` is said by an engine that counts the bytes of a layer as they come. One that does not
/// (doze-containers 0.1.12 and older) says a layer's whole size as it begins to fetch it, and nothing of one that is
/// here. So a layer that begins with nothing, or is here with its size, tells them apart; a size at `fetching` could be
/// either's, and `converting` and `done` have the size from both.
fn counts(state: &str, done_bytes: u64) -> bool {
    match state {
        "fetching" => done_bytes == 0,
        "cached" | "fetched" => done_bytes > 0,
        _ => false,
    }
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
    /// The pull of `reference`, asked for and not answered yet.
    #[must_use]
    pub fn of(reference: &str) -> Pull {
        Pull {
            reference: Some(reference.to_owned()),
            ..Pull::default()
        }
    }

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
            PullProgress::Layer {
                digest,
                state,
                done_bytes,
                ..
            } => {
                let d = digest.to_string();
                self.counted |= counts(state, *done_bytes);
                let mut known = self.seen.iter_mut().zip(&mut self.held);
                match known.find(|((seen, _), _)| *seen == d) {
                    Some(((_, was), held)) => {
                        was.clone_from(state);
                        *held = *done_bytes;
                    }
                    None => {
                        self.seen.push((d.clone(), state.clone()));
                        self.held.push(*done_bytes);
                    }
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

    /// How many bytes of it are here, until all are and its layers are being made ready; `None` before the first, and
    /// when the engine does not count them. The engine makes the first layers ready while the others still come.
    fn arrived(&self) -> Option<u64> {
        let any = |of: &str| self.seen.iter().any(|(_, state)| state == of);
        let here = self
            .held
            .iter()
            .fold(0, |sum: u64, b| sum.saturating_add(*b));
        let here = here.min(self.bytes);
        // An image can have one layer twice, which is spoken of once: then its bytes say that nothing is left.
        let unspoken = self.seen.len() < self.layers as usize && bytes(here) != bytes(self.bytes);
        let comes = any("fetching") || unspoken || !(any("converting") || any("done"));
        (self.counted && comes && here > 0).then_some(here)
    }

    /// `pulling an image · finding it`, `pulling an image · 12 of 41 MB`, `pulling an image · 6 of 6, converting`,
    /// `redis:8 ready · 41 MB`; from an engine that does not count bytes `pulling an image · 2 of 6 layers`.
    #[must_use]
    pub fn line(&self) -> String {
        if let Some((name, held)) = &self.ready {
            return format!("{name} ready · {}", bytes(*held));
        }
        let what = self.reference.as_deref().unwrap_or("an image");
        if self.layers == 0 {
            return format!("pulling {what} · finding it");
        }
        if let Some(here) = self.arrived() {
            return format!("pulling {what} · {}", bytes_of(here, self.bytes));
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

    const MB: u64 = 1 << 20;

    fn said(n: u8, state: &str, done_bytes: u64) -> PullProgress {
        let mut said = layer(n, state);
        if let PullProgress::Layer { done_bytes: b, .. } = &mut said {
            *b = done_bytes;
        }
        said
    }

    /// The line after each step of a pull of three layers, 10, 90 and 12 MB.
    fn lines(steps: &[(u8, &str, u64)]) -> Vec<String> {
        let mut p = Pull::default();
        p.apply(&PullProgress::Resolved {
            layers: 3,
            bytes: 112 * MB,
            reference: Some("db:1".to_owned()),
        });
        let each = steps.iter().map(|(n, state, b)| {
            p.apply(&said(*n, state, b * MB));
            p.line().replace("pulling db:1 · ", "")
        });
        each.collect()
    }

    /// An engine that counts: what is here, and never more than is.
    #[test]
    fn a_pull_says_the_bytes_that_are_here() {
        let steps = [
            (1, "cached", 10, "10 of 112 MB"),
            (2, "fetching", 0, "10 of 112 MB"),
            (3, "fetching", 0, "10 of 112 MB"),
            (2, "fetching", 31, "41 of 112 MB"),
            (3, "fetching", 12, "53 of 112 MB"),
            // The line broke, and the layer begins again.
            (2, "fetching", 0, "22 of 112 MB"),
            (2, "fetching", 90, "112 of 112 MB"),
            (2, "fetched", 90, "112 of 112 MB"),
            (3, "fetched", 12, "112 of 112 MB"),
            // All of it is here: what is done now is said by the layer.
            (2, "converting", 90, "2 of 3, converting"),
            (2, "done", 90, "2 of 3 layers"),
            (3, "converting", 12, "3 of 3, converting"),
            (3, "done", 12, "3 of 3 layers"),
        ];
        let said = lines(&steps.map(|(n, state, b, _)| (n, state, b)));
        assert_eq!(said, steps.map(|(.., line)| line));
    }

    /// Its first layers are made ready while the others come: the bytes are what is waited for.
    #[test]
    fn a_layer_made_ready_during_the_download_does_not_hide_the_bytes() {
        let steps = [
            (1, "fetching", 0, "downloading 3 layers, 112 MB"),
            (1, "fetched", 10, "10 of 112 MB"),
            (1, "converting", 10, "10 of 112 MB"),
            (2, "fetching", 31, "41 of 112 MB"),
            (1, "done", 10, "41 of 112 MB"),
            (2, "fetched", 90, "100 of 112 MB"),
            (2, "converting", 90, "100 of 112 MB"),
            (3, "fetched", 12, "2 of 3, converting"),
        ];
        let said = lines(&steps.map(|(n, state, b, _)| (n, state, b)));
        assert_eq!(said, steps.map(|(.., line)| line));
        // Its third layer is the first once more.
        let twice = lines(&[
            (1, "fetched", 10),
            (2, "fetched", 102),
            (1, "converting", 10),
        ]);
        assert_eq!(
            twice,
            ["10 of 112 MB", "112 of 112 MB", "1 of 3, converting"]
        );
    }

    /// An older engine says a layer's whole size as it begins: nothing of that is here yet.
    #[test]
    fn an_engine_that_does_not_count_has_its_layers_said() {
        let steps = [
            (1, "cached", 0, "1 of 3 layers"),
            (2, "fetching", 90, "1 of 3 layers"),
            (3, "fetching", 12, "1 of 3 layers"),
            (2, "fetched", 0, "1 of 3 layers"),
            (3, "fetched", 0, "1 of 3 layers"),
            (2, "converting", 90, "2 of 3, converting"),
            (2, "done", 90, "2 of 3 layers"),
        ];
        let said = lines(&steps.map(|(n, state, b, _)| (n, state, b)));
        assert_eq!(said, steps.map(|(.., line)| line));
    }

    /// The first that is heard of a layer can be bytes, which could be its size from an older engine: they are not said
    /// until something tells which engine it is, and then they count.
    #[test]
    fn bytes_that_could_be_a_size_wait_until_the_engine_is_known() {
        let said = lines(&[(1, "fetching", 3), (2, "fetching", 0)]);
        assert_eq!(said, ["downloading 3 layers, 112 MB", "3.0 of 112 MB"]);
        for (state, b, does) in [
            ("fetching", 0, true),
            ("fetching", 1, false),
            ("fetched", 1, true),
            ("fetched", 0, false),
            ("cached", 1, true),
            ("cached", 0, false),
            ("converting", 1, false),
            ("done", 1, false),
        ] {
            assert_eq!(counts(state, b), does, "{state} {b}");
        }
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
