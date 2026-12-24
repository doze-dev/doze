//! `use` blocks: a container of the shared stack that this stack has a part of (docs/port/containers/stack-block.md,
//! "`use`"). The container is the shared stack's, so the block says which one and nothing else; what a stack gets back
//! is where it is and the URL of its own part.
//!
//! A `use` is declared before any body is decoded, and what it publishes comes from the shared stack
//! ([`crate::Shares`]) or, with nobody to ask, is a stand-in, as a module's is in the shape pass.

use crate::attrs::join_host_port;
use crate::body::{Block, attrs_schema};
use crate::error::{At, Result, diag_error, pos_err};
use crate::eval::decode_string;
use crate::load::{Loader, Probes};
use crate::model::{Config, Instance, Kind, Spec, title};
use crate::shares::{self, Who};
use doze_hcl::Value;
use doze_hcl::diag::Range;
use doze_hcl::types::Type;
use doze_hcl::value::quote::go_quote;
use hcl_edit::Span;
use std::collections::BTreeMap;
use std::path::Path;

/// The block's word.
pub const BLOCK: &str = "use";
/// Its one argument: the container's name in the shared stack.
pub const CONTAINER: &str = "container";

/// The shared container a `use` stands for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Use {
    /// Its name in the shared stack.
    pub container: String,
}

impl<'a> Loader<'a, '_> {
    /// Declares a `use`: its name, claimed among the stack's, and the container it stands for.
    pub(crate) fn declare_use(&mut self, cfg: &mut Config, block: &Block<'a>) -> Result<()> {
        let name = block.label(0);
        let what = title(Kind::Use, "", name);
        let container = self.used_container(block, name, &what)?;
        if cfg.shared {
            return Err(pos_err(
                self.files,
                &block.def,
                format!("{what}: the shared stack's containers are its own"),
                format!("write container.{container}.address instead"),
            ));
        }
        if let Some(at) = first_other(block) {
            return Err(pos_err(
                self.files,
                &at,
                format!("{what} takes container and nothing else"),
                format!(
                    "image, port and the rest are set in {}",
                    shares::file(&cfg.shared_dir())
                ),
            ));
        }
        self.claim_name(&what, name, &block.def)?;
        cfg.instances.push(Instance {
            kind: Some(Kind::Use),
            ty: doze_projects::shared::NAME.into(),
            name: name.to_owned(),
            enabled: true,
            index: cfg.instances.len(),
            spec: Spec::Use(Use { container }),
            ..Instance::default()
        });
        Ok(())
    }

    /// The `container` the block names, else its label.
    fn used_container(&self, block: &Block<'a>, name: &str, what: &str) -> Result<String> {
        let (head, _, _) = block.body.partial_content(&attrs_schema(&[CONTAINER]));
        let Some(a) = head.attr(CONTAINER) else {
            return Ok(name.to_owned());
        };
        let container = self
            .in_ctx(None, Probes::No, |ctx| decode_string(a, ctx))
            .map_err(|ds| diag_error(self.files, ds))?;
        if container.trim().is_empty() {
            return Err(pos_err(
                self.files,
                &At::new(a.file, a.range),
                format!("{what}: container is empty"),
                format!(
                    "name a container of the shared stack, or leave it out for the one called {}",
                    go_quote(name)
                ),
            ));
        }
        Ok(container)
    }

    /// Publishes `use.<name>.*` to every other block, asking the shared stack for each unless this is the shape pass.
    /// Returns the names nobody answered for.
    pub(crate) fn publish_uses(&mut self, cfg: &Config) -> Result<Vec<String>> {
        let stack = cfg.stack();
        let who = Who {
            stack: &stack,
            dir: &cfg.dir,
            names: cfg.defaults.names,
        };
        let mut out = BTreeMap::new();
        let (mut stood_in, mut without_url) = (Vec::new(), BTreeMap::new());
        let mut secrets = Vec::new();
        for i in &cfg.instances {
            let Some(container) = i.uses() else { continue };
            let joined = if self.shape {
                None
            } else {
                self.opts.shares.join(who, container).map_err(|why| {
                    let at = self.decl_ranges.get(&i.name).cloned().unwrap_or_default();
                    pos_err(self.files, &at, format!("{}: {why}", i.title()), "")
                })?
            };
            let (address, url) = match joined {
                Some(j) => {
                    let url = (!j.url.is_empty()).then(|| Value::string(&j.url));
                    (j.address, url)
                }
                // What takes the url apart must not fail for a stand-in that has no such part, so it is unknown
                // (`stand_in`).
                None => {
                    stood_in.push(i.name.clone());
                    let url = Value::unknown_not_null(Type::String);
                    (join_host_port("127.0.0.1", "0"), Some(url))
                }
            };
            let mut attrs = BTreeMap::from([("address".to_owned(), Value::string(&address))]);
            match url {
                Some(url) => {
                    let reference = format!("{BLOCK}.{}.{}", i.name, crate::url::WORD);
                    secrets.push((url.clone(), reference));
                    attrs.insert(crate::url::WORD.to_owned(), url);
                }
                None => {
                    without_url.insert(i.name.as_str(), container);
                }
            }
            out.insert(i.name.clone(), Value::Object(attrs));
        }
        self.refuse_missing_url(cfg, &without_url)?;
        for (url, reference) in secrets {
            self.shown.add_value(&url, &reference);
        }
        self.set_var(BLOCK, Value::Object(out));
        Ok(stood_in)
    }

    /// Refuses the first `use.<name>.url` read of a container that gives none (`without`: by the use's name).
    fn refuse_missing_url(&self, cfg: &Config, without: &BTreeMap<&str, &str>) -> Result<()> {
        if without.is_empty() {
            return Ok(());
        }
        for f in &self.files.files {
            let mut read = Vec::new();
            crate::refs::walk_body(&f.body, &f.src, false, &mut read);
            for t in read.iter().filter(|t| t.root == BLOCK) {
                let (Some(name), Some(crate::url::WORD)) = (t.step(0), t.step(1)) else {
                    continue;
                };
                let Some(container) = without.get(name) else {
                    continue;
                };
                return Err(pos_err(
                    self.files,
                    &At::new(&f.name, t.range),
                    format!(
                        "use.{name}.url: the shared container {} has no url",
                        go_quote(container)
                    ),
                    format!(
                        "add per_stack {{ url = \"…\" }} to it in {}, or read use.{name}.address",
                        shares::file(&cfg.shared_dir())
                    ),
                ));
            }
        }
        Ok(())
    }

    /// For each `use` nobody answered for: that the shared stack on this machine has no such container, when it has not.
    pub(crate) fn use_warnings(&self, cfg: &Config, stood_in: &[String]) -> Vec<String> {
        if stood_in.is_empty() {
            return Vec::new();
        }
        // A shared stack that does not read says so itself, to whoever runs it.
        let Some(declared) = self.shared_containers(&cfg.shared_dir()) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for i in stood_in.iter().filter_map(|n| cfg.instance(n)) {
            let Some(container) = i.uses().filter(|c| !declared.iter().any(|d| d.is(c))) else {
                continue;
            };
            let at = self.decl_ranges.get(&i.name).cloned().unwrap_or_default();
            let why = if self.opts.shares.has_recipe(container) {
                format!(
                    "this machine has no shared container {} yet; doze up adds it from doze's recipe",
                    go_quote(container)
                )
            } else {
                let names: Vec<String> = declared.iter().map(Declared::name).collect();
                shares::not_declared(&cfg.shared_dir(), container, &names)
            };
            out.push(format!("{at}: {}: {why}", i.title()));
        }
        out
    }

    /// The containers the shared stack declares, read without evaluating anything; `None` when its files do not read.
    /// The files are the ones `doze … --shared` loads: every `*.hcl` of the folder, the overrides taken out.
    fn shared_containers(&self, dir: &Path) -> Option<Vec<Declared>> {
        let host = self.opts.host;
        let path = crate::files::path_string(dir);
        // No folder, or nothing in it: there is no shared stack yet.
        let Ok((names, _)) = crate::files::gather(host, &path) else {
            return Some(Vec::new());
        };
        let files = crate::files::read_all(host, &names, &self.opts.version).ok()?;
        let (base, _) = crate::overrides::split(&files).ok()?;
        let declared = base
            .iter()
            .flat_map(|f| f.body.blocks())
            .filter(|b| b.ident.as_str() == crate::container::words::BLOCK)
            .filter_map(|b| {
                let stamped = |by: &str| b.body.has_attribute(by);
                Some(Declared {
                    label: b.labels.first()?.as_str().to_owned(),
                    key: match () {
                        () if stamped("count") => Some("number"),
                        () if stamped("for_each") => Some("key"),
                        () => None,
                    },
                })
            })
            .collect();
        Some(declared)
    }
}

/// A `container` block of the shared stack, as its header has it.
#[derive(Debug)]
struct Declared {
    label: String,
    /// With a `count` or a `for_each` it declares `<label>_<key>`, one for each, and nothing called `<label>`: the
    /// word for that key.
    key: Option<&'static str>,
}

impl Declared {
    fn is(&self, name: &str) -> bool {
        if self.key.is_none() {
            return self.label == name;
        }
        name.strip_prefix(&self.label)
            .is_some_and(|key| key.starts_with('_'))
    }

    /// What a `use` may name, for the messages: how many there are takes an evaluation, so theirs is a pattern.
    fn name(&self) -> String {
        match self.key {
            None => self.label.clone(),
            Some(key) => format!("{}_<{key}>", self.label),
        }
    }
}

/// Where the first thing in the block that is not `container` is written: an argument, or a block in it.
fn first_other(block: &Block<'_>) -> Option<At> {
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
            .find(|a| a.key.as_str() != CONTAINER)
            .map(|a| range(a.key.span()));
        let nested = syntax.blocks().next().map(|b| range(b.ident.span()));
        let first = argument
            .into_iter()
            .chain(nested)
            .min_by_key(|r| r.start.byte);
        if let Some(r) = first {
            return Some(At::new(file, r));
        }
    }
    None
}
