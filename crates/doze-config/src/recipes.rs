//! doze's recipes for the containers projects share: for each image it can share, how the container is set up and how
//! one project's part of it is made, removed and reached. They are text (`recipes/*.hcl`), so no engine is named in the
//! code, and they are the only place a `per_stack` block is read.
//!
//! ```hcl
//! recipe "postgres" {
//!   from   = 16                  # the oldest version it is for; left out: every one
//!   before = "…"                 # why an older one is refused
//!
//!   image = asked.image          # the rest is a container block, with a per_stack
//!   …
//! }
//! ```
//!
//! `asked.image` is the image a project named and `asked.version` the number its tag starts with, so that one recipe
//! says what differs between versions.

use crate::body::{Block, Body, attrs_schema};
use crate::error::{Error, Result, diag_error, pos_err};
use crate::eval::{decode_int, decode_string};
use crate::files::Files;
use crate::host::Host;
use crate::load::{Loader, Options, Probes, Runnable};
use crate::model::{Config, Instance, Kind};
use crate::modules::NoModules;
use crate::shared_image::{self, SharedImage};
use crate::shares::NoShares;
use doze_hcl::Value;
use doze_hcl::decode::{BodyRef, Schema};
use doze_oci::Reference;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

const BLOCK: &str = "recipe";
const FROM: &str = "from";
const BEFORE: &str = "before";
/// What a recipe reads of the image it is used for.
const ASKED: &str = "asked";

/// The files of this binary, by name.
const DOZE: [(&str, &str); 2] = [
    ("postgres.hcl", include_str!("../recipes/postgres.hcl")),
    ("valkey.hcl", include_str!("../recipes/valkey.hcl")),
];

/// Recipes, read.
#[derive(Debug)]
pub struct Recipes {
    files: Files,
    heads: Vec<Head>,
}

/// What a recipe says of itself.
#[derive(Debug)]
struct Head {
    /// The image it is for, as a person writes it (`valkey/valkey`), and spelled out.
    name: String,
    repository: String,
    from: u32,
    before: String,
}

/// The recipes this doze has.
pub fn doze() -> std::result::Result<&'static Recipes, String> {
    static READ: LazyLock<std::result::Result<Recipes, String>> =
        LazyLock::new(|| Recipes::read(&DOZE).map_err(|e| e.text));
    READ.as_ref().map_err(Clone::clone)
}

impl Recipes {
    /// Reads recipe files, each a name for the messages and its text.
    pub fn read(texts: &[(&str, &str)]) -> Result<Recipes> {
        let mut files = Files::default();
        for (name, text) in texts {
            files.push(name, text, "dev")?;
        }
        let heads = with_loader(&files, |l| l.blocks()?.iter().map(|b| l.head(b)).collect())?;
        Ok(Recipes { files, heads })
    }

    /// Whether one of them is for `image`; an error says why not, and what there is.
    pub fn has(&self, image: &SharedImage) -> std::result::Result<(), String> {
        self.of(image).map(|_| ())
    }

    /// The container `image` is shared as, called `name`.
    pub fn container(
        &self,
        name: &str,
        image: &SharedImage,
    ) -> std::result::Result<Instance, String> {
        let which = self.of(image)?;
        with_loader(&self.files, |l| l.recipe(name, image, which)).map_err(|e| e.text)
    }

    fn of(&self, image: &SharedImage) -> std::result::Result<usize, String> {
        let repository = image.repository();
        let found = self
            .heads
            .iter()
            .enumerate()
            .find(|(_, h)| h.repository == repository);
        match found {
            Some((which, h)) if image.version() >= h.from => Ok(which),
            Some((_, h)) => Err(format!(
                "{image} cannot be shared: before {}, {}. doze shares {}",
                h.from,
                h.before,
                self.listed()
            )),
            None => Err(format!(
                "doze has no recipe for sharing {image}. It shares {}",
                self.listed()
            )),
        }
    }

    /// `postgres (16 and later) and valkey/valkey`.
    fn listed(&self) -> String {
        let all: Vec<String> = self
            .heads
            .iter()
            .map(|h| match h.from {
                0 => h.name.clone(),
                from => format!("{} ({from} and later)", h.name),
            })
            .collect();
        match all.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            _ => all.concat(),
        }
    }
}

/// Runs `f` with a loader that reads `files` as recipes: nothing of this machine is in what they say.
fn with_loader<R>(files: &Files, f: impl FnOnce(&mut Loader<'_, '_>) -> Result<R>) -> Result<R> {
    let opts = Options {
        host: &Nowhere,
        modules: &NoModules,
        vars: BTreeMap::new(),
        version: "dev".into(),
        shares: &NoShares,
    };
    let funcs = crate::load::functions(&Nowhere);
    let probes = crate::runspec::functions();
    let mut l = Loader::new(files, &opts, false, &funcs, &probes);
    l.recipes = true;
    f(&mut l)
}

impl<'a> Loader<'a, '_> {
    /// Every `recipe` block, in the order of the files.
    fn blocks(&self) -> Result<Vec<Block<'a>>> {
        let bodies = self.files.files.iter();
        let bodies = bodies.map(|f| BodyRef::file(&f.body, &f.src, &f.name));
        let schema = Schema::default().block(BLOCK, &["image"]);
        let (content, ds) = Body::new(BodyRef::merge(bodies.collect())).content(&schema);
        if ds.has_errors() {
            return Err(diag_error(self.files, ds));
        }
        Ok(content.blocks)
    }

    fn head(&self, b: &Block<'a>) -> Result<Head> {
        let (head, _, _) = b.body.partial_content(&attrs_schema(&[FROM, BEFORE]));
        let bad = |ds| diag_error(self.files, ds);
        let from = match head.attr(FROM) {
            Some(a) => self
                .in_ctx(None, Probes::No, |ctx| decode_int(a, ctx))
                .map_err(bad)?,
            None => 0,
        };
        let before = match head.attr(BEFORE) {
            Some(a) => self
                .in_ctx(None, Probes::No, |ctx| decode_string(a, ctx))
                .map_err(bad)?,
            None => String::new(),
        };
        let fail = |why: &str| pos_err(self.files, &b.def, format!("a recipe's {why}"), "");
        let from = u32::try_from(from).map_err(|_| fail("from is a version's first number"))?;
        if (from == 0) != before.is_empty() {
            return Err(fail("from and before go together"));
        }
        let image: Reference = b
            .label(0)
            .parse()
            .map_err(|_| fail("label is the name of an image"))?;
        Ok(Head {
            name: shared_image::name(&image),
            repository: shared_image::repository(&image),
            from,
            before,
        })
    }

    /// The `which`th recipe, for `image`.
    fn recipe(&mut self, name: &str, image: &SharedImage, which: usize) -> Result<Instance> {
        let blocks = self.blocks()?;
        let b = blocks
            .get(which)
            .ok_or_else(|| Error::msg("no such recipe"))?;
        let (_, body, _) = b.body.partial_content(&attrs_schema(&[FROM, BEFORE]));
        let asked = BTreeMap::from([
            ("image".to_owned(), Value::string(&image.to_string())),
            ("version".to_owned(), Value::int(image.version().into())),
        ]);
        let run = Runnable {
            name: name.to_owned(),
            kind: Kind::Container,
            def: b.def.clone(),
            body: body.clone(),
            stamp: Some(BTreeMap::from([(ASKED.to_owned(), Value::Object(asked))])),
            enabled: true,
            waits: BTreeMap::new(),
            shared: None,
        };
        let mut cfg = Config::default();
        let decl = self.container_decl(&body, &run, name.to_owned())?;
        cfg.containers.push(decl);
        let mut inst = self.container(&cfg, &run, &body)?;
        inst.enabled = true;
        if inst.container().is_none_or(|c| c.per_stack.is_none()) {
            return Err(pos_err(
                self.files,
                &b.def,
                "a recipe needs a per_stack: how one project's part is reached",
                "",
            ));
        }
        Ok(inst)
    }
}

/// The machine a recipe is read on: none.
#[derive(Debug)]
struct Nowhere;

impl Host for Nowhere {
    fn env_lookup(&self) -> doze_hcl::funcs::EnvLookup {
        Arc::new(|_: &str| None)
    }
    fn cwd(&self) -> PathBuf {
        PathBuf::new()
    }
    fn home_dir(&self) -> Option<PathBuf> {
        None
    }
    fn valid_domain(&self, _host: &str) -> std::result::Result<(), String> {
        Ok(())
    }
    fn route_domain(&self, host: &str) -> String {
        host.to_owned()
    }
    fn check_certificate(
        &self,
        _cert: &Path,
        _key: &Path,
        _domain: &str,
    ) -> std::result::Result<(), String> {
        Ok(())
    }
}
