//! `shared = true` on a `container` (docs/port/containers/stack-block.md): every project that names the same image uses
//! one container, and each has a part of its own in it. The image decides everything about it, so the block says the
//! image and nothing else, and the answer is the same whichever project came first.
//!
//! It is declared as any container is, by name first. What it publishes comes from whoever runs it ([`crate::Shares`])
//! or, with nobody to ask, is a stand-in, as a module's is in the shape pass.

use crate::attrs::join_host_port;
use crate::body::{Block, attrs_schema};
use crate::container::words as w;
use crate::error::{At, Result, diag_error, pos_err};
use crate::eval::{decode_bool, decode_string};
use crate::load::{Loader, Probes};
use crate::model::{Config, ContainerDecl, Instance, Kind, Ref, Spec, title};
use crate::shared_image::SharedImage;
use crate::shares::Who;
use doze_hcl::Value;
use doze_hcl::diag::Range;
use doze_hcl::types::Type;
use hcl_edit::Span;
use std::collections::BTreeMap;

/// The way out of each refusal here.
const OWN: &str = "leave shared out, and the container is this project's own";

impl<'a> Loader<'a, '_> {
    /// The image `block` shares; `None` for a container of the stack's own. Asked once for the block, not for each of
    /// its stamps: a shared container has no `count` and no `for_each`.
    pub(crate) fn shared_image(&self, block: &Block<'a>) -> Result<Option<SharedImage>> {
        let (head, _, _) = block
            .body
            .partial_content(&attrs_schema(&[w::SHARED, w::IMAGE]));
        let Some(a) = head.attr(w::SHARED) else {
            return Ok(None);
        };
        let shared = self
            .in_ctx(None, Probes::No, |ctx| decode_bool(a, ctx))
            .map_err(|ds| diag_error(self.files, ds))?;
        if !shared {
            return Ok(None);
        }
        let what = title(Kind::Container, "", block.label(0));
        if let Some((at, word)) = first_other(block) {
            return Err(pos_err(
                self.files,
                &at,
                format!("{what}: {word} has no place beside shared = true"),
                format!(
                    "a container that projects share is set up the same for each of them; {OWN}"
                ),
            ));
        }
        let Some(a) = head.attr(w::IMAGE) else {
            return Err(pos_err(
                self.files,
                &block.def,
                format!("{what}: shared = true needs an image"),
                "projects that name the same image share one container, as in image = \"postgres:18\"",
            ));
        };
        let written = self
            .in_ctx(None, Probes::No, |ctx| decode_string(a, ctx))
            .map_err(|ds| diag_error(self.files, ds))?;
        let refused = |why: String| {
            pos_err(
                self.files,
                &At::new(a.file, a.range),
                format!("{what}: {why}"),
                OWN,
            )
        };
        let image = SharedImage::read(&written).map_err(refused)?;
        self.opts.shares.recipe(&image).map_err(refused)?;
        Ok(Some(image))
    }

    /// Publishes `container.<name>.*` of each shared container to every other block, asking for it unless this is the
    /// shape pass.
    pub(crate) fn publish_shared(&mut self, cfg: &Config) -> Result<()> {
        let stack = cfg.stack();
        let who = Who {
            stack: &stack,
            dir: &cfg.dir,
            names: cfg.defaults.names,
        };
        for ContainerDecl { name, shared, .. } in &cfg.containers {
            let Some(image) = shared else { continue };
            let joined = if self.shape {
                None
            } else {
                self.opts.shares.join(who, image).map_err(|why| {
                    let at = self.decl_ranges.get(name).cloned().unwrap_or_default();
                    let what = title(Kind::Container, "", name);
                    pos_err(self.files, &at, format!("{what}: {why}"), "")
                })?
            };
            let (address, url) = match joined {
                Some(j) => (j.address, Value::string(&j.url)),
                // What takes the url apart must not fail for a stand-in that has no such part, so it is unknown
                // (`stand_in`).
                None => (
                    join_host_port("127.0.0.1", "0"),
                    Value::unknown_not_null(Type::String),
                ),
            };
            // It has this stack's password in it.
            self.shown
                .add_value(&url, &format!("{}.{name}.{}", w::BLOCK, crate::url::WORD));
            self.secrets.add_url(Ref {
                kind: Kind::Container,
                name: name.clone(),
            });
            self.publish(w::BLOCK, name, published(name, &address, url));
        }
        Ok(())
    }
}

/// The instance `name` of a container projects share: nothing this stack runs, so it has no port and no sleep here.
pub(crate) fn instance(name: &str, image: SharedImage) -> Instance {
    Instance {
        kind: Some(Kind::Container),
        ty: crate::container::CONTAINER_ENGINE.into(),
        name: name.to_owned(),
        spec: Spec::Shared(image),
        ..Instance::default()
    }
}

/// What a container's references read, but for `data`: it keeps none in this stack.
fn published(name: &str, address: &str, url: Value) -> Value {
    let (host, port) = crate::url::reached_at(address).unwrap_or_default();
    Value::Object(BTreeMap::from([
        ("name".to_owned(), Value::string(name)),
        ("address".to_owned(), Value::string(address)),
        ("host".to_owned(), Value::string(&host)),
        (
            "port".to_owned(),
            Value::int(port.parse::<i64>().unwrap_or_default()),
        ),
        (crate::url::WORD.to_owned(), url),
    ]))
}

/// The first thing in the block that is neither `image` nor `shared`, an argument or a block in it: where, and its
/// word.
fn first_other(block: &Block<'_>) -> Option<(At, String)> {
    let body = &block.body;
    let parts = body
        .base()
        .syntax()
        .chain(body.over().into_iter().flat_map(|o| o.syntax()));
    for (syntax, src, file) in parts {
        let range = |span: Option<std::ops::Range<usize>>| -> Range {
            span.map(|s| src.range(s)).unwrap_or_default()
        };
        let argument = syntax
            .attributes()
            .find(|a| ![w::IMAGE, w::SHARED].contains(&a.key.as_str()))
            .map(|a| (range(a.key.span()), a.key.as_str()));
        let nested = syntax
            .blocks()
            .next()
            .map(|b| (range(b.ident.span()), b.ident.as_str()));
        let first = argument
            .into_iter()
            .chain(nested)
            .min_by_key(|(r, _)| r.start.byte);
        if let Some((r, word)) = first {
            return Some((At::new(file, r), word.to_owned()));
        }
    }
    None
}
