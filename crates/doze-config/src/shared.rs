//! `shared = true` on a `container`, and its `shared_name` (docs/containers.md): every project that says
//! the same name uses one container. The rest of the block is an ordinary container's and is read as one; what it comes
//! to are the container's settings ([`crate::shared_settings`]), which must be the same in each of those projects. So the
//! block may hold nothing that is this project's alone.
//!
//! It is read before the blocks around it, as they need its address, and it can wait for none of them.

use crate::attrs::join_host_port;
use crate::body::{Block, attrs_schema};
use crate::container::words as w;
use crate::error::{At, Error, Result, diag_error, pos_err};
use crate::eval::{decode_bool, decode_string, eval};
use crate::load::{Declared, Loader, Probes, Runnable};
use crate::model::{Config, Instance, Kind, Spec, title};
use crate::paths::domain_label;
use crate::refs::referenced;
use crate::shared_settings::{
    LONGEST, NOT_A_NAME, SharedContainer, SharedSettings, name_of, valid_name,
};
use crate::shares::{Answer, Differs, Named, Who};
use doze_hcl::Value;
use doze_hcl::decode::Attr;
use doze_hcl::diag::Range;
use doze_hcl::value::quote::go_quote;
use doze_order::Keyed;
use hcl_edit::Span;
use std::collections::BTreeMap;

/// The way out of each refusal here.
const OWN: &str = "or leave shared out, and the container is this project's own";

const ONE: &str = "a name is one container: write a block for each, with a shared_name of its own";

/// What has no place in the block, and why.
const NOT_BESIDE: [(&str, &str); 5] = [
    ("count", ONE),
    ("for_each", ONE),
    (
        "enabled",
        "another project may be using it, so this one cannot turn it off: take the block out to do without it",
    ),
    (
        "after",
        "it starts for whichever project wants it first, so it cannot wait for a block of this one",
    ),
    (
        "build",
        "doze builds no image: build it, and write its name as the image",
    ),
];

/// The roots of a reference to a block.
const BLOCKS: [&str; 5] = ["module", "app", "service", "task", "container"];

/// An error of the container `what`, at `a`'s value.
type AtValue<'l> = &'l dyn Fn(&Attr<'_>, String, &str) -> Error;

impl<'a> Loader<'a, '_> {
    /// The name `block` shares its container under; `None` for one of the project's own. Asked once for the block, not
    /// for each of its stamps, as a shared one has none.
    pub(crate) fn shared_name(&self, block: &Block<'a>) -> Result<Option<String>> {
        let (head, _, _) =
            block
                .body
                .partial_content(&attrs_schema(&[w::SHARED, w::SHARED_NAME, w::IMAGE]));
        let what = title(Kind::Container, "", block.label(0));
        let fail = |a: &Attr<'_>, why: String, fix: &str| {
            let at = At::new(a.file, a.range);
            pos_err(self.files, &at, format!("{what}: {why}"), fix)
        };
        let shared = match head.attr(w::SHARED) {
            Some(a) => self.is_shared(a, &fail)?,
            None => false,
        };
        let given = match head.attr(w::SHARED_NAME) {
            Some(a) => self.given_name(a, &fail)?.map(|name| (a, name)),
            None => None,
        };
        if !shared {
            return match given {
                Some((a, _)) => Err(pos_err(
                    self.files,
                    &At::new(a.file, a.name_range),
                    format!(
                        "{what}: shared_name names a shared container, and this one is not shared"
                    ),
                    "add shared = true, or take shared_name out",
                )),
                None => Ok(None),
            };
        }
        self.only_what_is_shared(block, &what)?;
        if let Some((_, name)) = given {
            return Ok(Some(name));
        }
        let Some(image) = head.attr(w::IMAGE) else {
            return Err(pos_err(
                self.files,
                &block.def,
                format!("{what}: shared = true needs an image"),
                "say what it runs, as in image = \"postgres:18\"",
            ));
        };
        let written = self
            .in_ctx(None, Probes::No, |ctx| decode_string(image, ctx))
            .map_err(|ds| diag_error(self.files, ds))?;
        let name = name_of(&written).ok_or_else(|| {
            fail(
                image,
                format!(
                    "{} makes no name to share the container under",
                    go_quote(&written)
                ),
                "write one: shared_name = \"<name>\"",
            )
        })?;
        Ok(Some(name))
    }

    /// `shared`, which is true or false. A name there is told where it goes.
    fn is_shared(&self, a: &Attr<'a>, fail: AtValue<'_>) -> Result<bool> {
        let (v, _) = self.in_ctx(None, Probes::No, |ctx| eval(a, ctx));
        if let Some(name) = v.as_str().filter(|s| !["true", "false"].contains(s)) {
            let name = if valid_name(name) { name } else { "<name>" };
            return Err(fail(
                a,
                "shared is true or false, not a name".into(),
                &format!("write shared = true, and shared_name = \"{name}\" beside it"),
            ));
        }
        self.in_ctx(None, Probes::No, |ctx| decode_bool(a, ctx))
            .map_err(|ds| diag_error(self.files, ds))
    }

    /// `shared_name`, which is a text; `None` for `null`.
    fn given_name(&self, a: &Attr<'a>, fail: AtValue<'_>) -> Result<Option<String>> {
        let (v, ds) = self.in_ctx(None, Probes::No, |ctx| eval(a, ctx));
        if ds.has_errors() {
            return Err(diag_error(self.files, ds));
        }
        match &v {
            Value::String(s) if valid_name(s) => Ok(Some(s.clone())),
            Value::String(s) => Err(fail(
                a,
                format!("shared_name = {} is {NOT_A_NAME}", go_quote(s)),
                "",
            )),
            v if v.is_null() => Ok(None),
            _ => Err(fail(
                a,
                "shared_name is a text".into(),
                "write it in quotes, as in shared_name = \"analytics\"",
            )),
        }
    }

    /// Refuses what is this project's alone: the words of [`NOT_BESIDE`], and a value read from another block.
    fn only_what_is_shared(&self, block: &Block<'a>, what: &str) -> Result<()> {
        if let Some((at, word, why)) = not_beside(block) {
            return Err(pos_err(
                self.files,
                &at,
                format!("{what}: {word} has no place beside shared = true"),
                format!("{why}; {OWN}"),
            ));
        }
        let read = referenced(&block.body);
        let Some(t) = read.iter().find(|t| BLOCKS.contains(&t.root.as_str())) else {
            return Ok(());
        };
        let name = t.step(0).map_or_else(String::new, |n| format!(".{n}"));
        Err(pos_err(
            self.files,
            &At::new(block.body.file_name(), t.range),
            format!("{what}: a shared container cannot read {}{name}", t.root),
            format!(
                "it is one container for every project that uses it, and another project has no such block: write the value itself, or a variable; {OWN}"
            ),
        ))
    }

    /// Reads each shared container's block, and then asks for each, unless this is the shape pass. Every other block may
    /// then read its address.
    pub(crate) fn join_shared(&mut self, cfg: &mut Config, known: &Declared) -> Result<()> {
        let mut all: Vec<(&Runnable<'a>, SharedContainer)> = Vec::new();
        for r in &self.runnables {
            let Some(name) = &r.shared else { continue };
            let Some(shared) = self.settled(cfg, r, name)? else {
                continue;
            };
            // Two blocks of one name are one container, so they too must have the same settings.
            let twin = all.iter().find(|(_, s)| s.name == *name);
            if let Some((first, other)) = twin.filter(|(_, s)| s.settings != shared.settings) {
                let d = Differs {
                    projects: vec![title(Kind::Container, "", &first.name)],
                    settings: shared.settings.differs(&other.settings),
                    unwritten: Vec::new(),
                    unseen: Vec::new(),
                };
                return Err(self.not_had(r, &d.sentence(name), d.fix(name, &cfg.stack())));
            }
            all.push((r, shared));
        }
        for (r, shared) in all {
            let stack = cfg.stack();
            let who = Who {
                stack: &stack,
                dir: &cfg.dir,
                names: cfg.defaults.names,
            };
            let host = own_host(cfg, known, &r.name);
            let named = Named {
                block: &r.name,
                host: &host,
            };
            let answer = if self.shape {
                Answer::Nobody
            } else {
                self.opts.shares.join(who, named, &shared)
            };
            let (address, ports) = match answer {
                Answer::Ready(j) => (j.address, j.ports),
                Answer::Nobody => {
                    let host = match host.is_empty() {
                        true => shared.host(cfg.defaults.names),
                        false => host,
                    };
                    (shared.address_at(&host), shared.ports_at(&host))
                }
                Answer::Differs(d) => {
                    let fix = d.fix(&shared.name, who.stack);
                    return Err(self.not_had(r, &d.sentence(&shared.name), fix));
                }
                Answer::NotAvailable(why) => return Err(self.not_had(r, &why, String::new())),
            };
            if let Some(decl) = cfg.containers.iter_mut().find(|c| c.name == r.name) {
                decl.shared = Some(Box::new(shared));
                (decl.address, decl.port_addresses) = (address, ports);
            }
        }
        Ok(())
    }

    /// Why the block `r` does not get its container.
    fn not_had(&self, r: &Runnable<'a>, why: &str, fix: String) -> Error {
        let what = title(Kind::Container, "", &r.name);
        pos_err(self.files, &r.def, format!("{what}: {why}"), fix)
    }

    /// The container the block `r` shares as `name`, its settings resolved.
    fn settled(
        &self,
        cfg: &Config,
        r: &Runnable<'a>,
        name: &str,
    ) -> Result<Option<SharedContainer>> {
        let what = title(Kind::Container, "", &r.name);
        self.refuse_args(Kind::Container, &what, &r.body)?;
        let i = self.container(cfg, r, &r.body)?;
        let env_file = i.container().map(|c| c.env_file.clone());
        Ok(
            SharedSettings::of(&i).map(|(settings, unread)| SharedContainer {
                name: name.to_owned(),
                settings,
                env_file: env_file.unwrap_or_default(),
                unread,
            }),
        )
    }
}

/// The name of `block` in its stack; empty when it can have none: names are off, a part of it is no host part, the stack has
/// the name of the shared ones' own place, or another block has the same one.
fn own_host(cfg: &Config, known: &Declared, block: &str) -> String {
    let (label, stack) = (domain_label(block), cfg.stack());
    let fits = |l: &str| (1..=LONGEST).contains(&l.len());
    let same = known.kind.keys().filter(|o| domain_label(o) == label);
    if !cfg.defaults.names
        || !fits(&label)
        || !fits(&stack)
        || stack == doze_projects::shared::NAME
        || same.count() > 1
    {
        return String::new();
    }
    cfg.domain_for(block)
}

impl SharedContainer {
    /// Where a project reaches it, as far as doze.hcl says; empty without a port. With names off, the daemon that runs it
    /// may have had to give it another port.
    #[must_use]
    pub fn address(&self, names: bool) -> String {
        self.address_at(&self.host(names))
    }

    /// Its host among the shared containers; 127.0.0.1 without names.
    #[must_use]
    pub fn host(&self, names: bool) -> String {
        if !names {
            return "127.0.0.1".into();
        }
        let (shared, zone) = (doze_projects::shared::NAME, crate::paths::DOMAIN_SUFFIX);
        format!("{}.{shared}.{zone}", self.name)
    }

    /// Each of its other ports at `host`, by name.
    #[must_use]
    pub fn ports_at(&self, host: &str) -> BTreeMap<String, String> {
        let each = self.settings.ports().iter();
        each.map(|p| (p.name.clone(), join_host_port(host, &p.port.to_string())))
            .keyed()
    }

    /// Its port at `host`; empty without one.
    fn address_at(&self, host: &str) -> String {
        match self.settings.port() {
            0 => String::new(),
            port => join_host_port(host, &port.to_string()),
        }
    }
}

/// The instance `name` of a shared container: nothing this stack runs, so it has no port and no sleep here.
pub(crate) fn instance(name: &str, shared: Box<SharedContainer>) -> Instance {
    Instance {
        kind: Some(Kind::Container),
        ty: crate::container::CONTAINER_ENGINE.into(),
        name: name.to_owned(),
        spec: Spec::Shared(shared),
        ..Instance::default()
    }
}

/// The first thing in the block that is one of [`NOT_BESIDE`]: where, its word, and why.
fn not_beside(block: &Block<'_>) -> Option<(At, &'static str, &'static str)> {
    let refused = |word: &str| NOT_BESIDE.iter().find(|(w, _)| *w == word);
    let body = &block.body;
    let parts = body
        .base()
        .syntax()
        .chain(body.over().into_iter().flat_map(|o| o.syntax()));
    for (syntax, src, file) in parts {
        let range = |span: Option<std::ops::Range<usize>>| -> Range {
            span.map(|s| src.range(s)).unwrap_or_default()
        };
        let arguments = syntax
            .attributes()
            .filter_map(|a| Some((range(a.key.span()), refused(a.key.as_str())?)));
        let nested = syntax
            .blocks()
            .filter_map(|b| Some((range(b.ident.span()), refused(b.ident.as_str())?)));
        let first = arguments.chain(nested).min_by_key(|(r, _)| r.start.byte);
        if let Some((r, (word, why))) = first {
            return Some((At::new(file, r), word, why));
        }
    }
    None
}
