//! The containers' verbs: what `start`, `stop`, `restart`, `rm` and `run -d` did (`Container` documents, or `Removed`
//! for `rm`), `images` (`Image` documents) and `inspect` (the container as the engine keeps it).

use super::container::container_doc;
use crate::out::{Render, doc, list, object, rfc3339, short_id};
use crate::paint::Paint;
use crate::table::{self, Give};
use doze_containers_client::control::{ImageView, VolumeView};
use doze_containers_view::Container;
use doze_containers_view::Here;
use doze_containers_view::format::bytes;
use doze_containers_view::stock::ImageRow;
use doze_containers_view::verbs::{self, Did};
use doze_containers_view::{Line, Tone};
use serde_json::{Value, json};

/// One container a verb acted on, as it was left.
pub(crate) struct Acted {
    pub view: Container,
    pub did: Did,
    pub took_ms: Option<u64>,
}

/// What a verb did to each container named, and what is said about them after (a stack's note, what to type next).
pub(crate) struct Verbed {
    pub acted: Vec<Acted>,
    pub notes: Vec<Line>,
    /// How far a name gets on this machine.
    pub here: Here,
    /// The names it was refused for, as error documents naming the container (`sleep`): after the others in JSON.
    pub refused: Vec<Value>,
    /// The unnamed volumes that stay of a removed container, by its id.
    pub left: Vec<(String, VolumeView)>,
}

impl Render for Verbed {
    fn human(&self, p: Paint) -> String {
        let lines: Vec<Line> = self
            .acted
            .iter()
            .map(|a| verbs::did_line(&a.view.name, a.did, a.took_ms))
            .collect();
        p.block(&lines)
    }

    fn notes(&self, p: Paint) -> String {
        p.block(&self.notes)
    }

    fn doc(&self) -> Value {
        let one = |a: &Acted| {
            if a.did == Did::Removed {
                let its = self.left.iter().filter(|(id, _)| *id == a.view.id);
                let left: Vec<Value> = its
                    .map(|(_, v)| json!({"name": v.name, "bytes": v.bytes}))
                    .collect();
                let left = (!left.is_empty()).then_some(left);
                let v = json!({"id": a.view.id, "name": a.view.name, "volumesLeft": left});
                return doc("Removed", object(v));
            }
            let mut d = container_doc(&a.view, self.here);
            if let Value::Object(m) = &mut d {
                m.insert("did".into(), a.did.words().into());
                if let Some(ms) = a.took_ms {
                    m.insert("tookMs".into(), ms.into());
                }
            }
            d
        };
        match (self.acted.as_slice(), self.refused.is_empty()) {
            ([a], true) => one(a),
            (all, _) => list(all.iter().map(one).chain(self.refused.clone()).collect()),
        }
    }
}

/// `pull`: the image, ready.
pub(crate) struct Pulled(pub ImageView);

fn image_doc(i: &ImageView) -> Value {
    doc(
        "Image",
        object(json!({
            "digest": i.digest.to_string(),
            "references": i.references,
            "platform": i.platform.to_string(),
            "uniqueBytes": i.unique_bytes,
            "sharedBytes": i.shared_bytes,
            "pulledAt": rfc3339(i.pulled_ms),
            "origin": i.origin,
            // The containers that use it, by id, as the engine says it: what a clean-up keeps it for.
            "usedBy": i.used_by,
        })),
    )
}

impl Render for Pulled {
    fn human(&self, p: Paint) -> String {
        let row = ImageRow::of(&self.0, self.0.pulled_ms);
        let line = Line::new()
            .good("●")
            .text(format!(" {} ", row.name))
            .dim(format!("ready · {}", row.size));
        p.block(&[line])
    }

    fn doc(&self) -> Value {
        image_doc(&self.0)
    }
}

/// `images`: the images the engine holds.
pub(crate) struct Images {
    pub items: Vec<ImageView>,
    pub now_ms: u64,
}

const IMAGES: [&str; 5] = ["IMAGE", "SIZE", "SHARED", "ADDED", "PLATFORM"];

/// What the images give up in a narrow window, first to last.
const IMAGE_GIVES: [Give; 5] = [
    Give::Drop("PLATFORM"),
    Give::Drop("ADDED"),
    Give::Cut("IMAGE", 32),
    Give::Drop("SHARED"),
    Give::Cut("IMAGE", 20),
];

impl Render for Images {
    fn human(&self, p: Paint) -> String {
        if self.items.is_empty() {
            return String::new();
        }
        let rows: Vec<Vec<Line>> = self
            .items
            .iter()
            .map(|i| {
                let r = ImageRow::of(i, self.now_ms);
                let name = match r.more_names {
                    0 => Line::of(r.name),
                    n => Line::of(r.name).dim(format!(" +{n}")),
                };
                vec![
                    name,
                    // The whole image, as `docker images` sizes it; what of it others share is beside it.
                    Line::of(bytes(i.unique_bytes + i.shared_bytes)),
                    Line::new().span(Tone::Dim, r.shared.unwrap_or_else(|| "-".into())),
                    Line::of(r.pulled),
                    Line::new().dim(r.platform),
                ]
            })
            .collect();
        format!("{}\n", table::draw(&IMAGES, &rows, p, &IMAGE_GIVES))
    }

    fn notes(&self, p: Paint) -> String {
        let said = match self.items.len() {
            0 => "no images yet".to_owned(),
            1 => "1 image".to_owned(),
            n => format!("{n} images"),
        };
        p.block(&[Line::of(said)])
    }

    fn ids(&self) -> Vec<String> {
        let id = |i: &ImageView| short_id(&i.digest.to_string());
        self.items.iter().map(id).collect()
    }

    fn doc(&self) -> Value {
        list(self.items.iter().map(image_doc).collect())
    }
}

/// What was asked for at create, as the engine keeps it, with what was not set left out (absent rather than `null`
/// or empty).
fn pruned(v: Value) -> Value {
    match v {
        Value::Object(mut m) => {
            m.retain(|_, v| {
                *v = pruned(v.take());
                match v {
                    Value::Null => false,
                    Value::Bool(b) => *b,
                    Value::Number(n) => n.as_f64() != Some(0.0),
                    Value::String(s) => !s.is_empty(),
                    Value::Array(a) => !a.is_empty(),
                    Value::Object(o) => !o.is_empty(),
                }
            });
            Value::Object(m)
        }
        Value::Array(a) => Value::Array(a.into_iter().map(pruned).collect()),
        other => other,
    }
}

/// `inspect`: each container as the engine keeps it, JSON in every mode.
pub(crate) struct Inspected {
    pub all: Vec<Container>,
    /// How far a name gets on this machine.
    pub here: Here,
}

impl Inspected {
    fn one(&self, c: &Container) -> Value {
        let mut d = container_doc(c, self.here);
        if let (Value::Object(m), Ok(request)) = (&mut d, serde_json::to_value(&c.request)) {
            m.insert("request".into(), pruned(request));
        }
        d
    }
}

impl Render for Inspected {
    fn human(&self, _p: Paint) -> String {
        format!("{}\n", crate::out::text(self.doc(), true))
    }

    fn doc(&self) -> Value {
        match self.all.as_slice() {
            [c] => self.one(c),
            all => list(all.iter().map(|c| self.one(c)).collect()),
        }
    }
}
