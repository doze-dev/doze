//! The modules a stack uses, as far as this machine's own documentation of them tells (`doze modules docs` keeps it):
//! each module's arguments, so doze.hcl can be checked without running a module, fetching one or touching the lock.
//! The documentation describes the registry's newest release; when doze.lock pins one this machine has no index entry
//! for, the documentation is older than the pin and is not used.

use crate::cmd::fetch;
use crate::ctx::Ctx;
use crate::lock;
use crate::project::Project;
use crate::registry::source::Source;
use doze_control::UncheckedView;
use doze_module_proto::msg::hello::Schema;
use std::collections::BTreeMap;

/// Module types to their arguments; a type this machine cannot say anything about is not in it.
#[derive(Debug, Default)]
pub(crate) struct Documented {
    schemas: BTreeMap<String, Schema>,
}

impl doze_config::Modules for Documented {
    fn lookup(&self, _ty: &str, _version: &str) -> Option<doze_config::ModuleInfo> {
        None
    }
    fn cached(&self, _ty: &str) -> Option<doze_config::ModuleInfo> {
        None
    }
    fn names(&self) -> Vec<String> {
        Vec::new()
    }
    fn arguments(&self, ty: &str, _version: &str) -> Option<Schema> {
        self.schemas.get(ty).cloned()
    }
}

impl Documented {
    /// What this machine knows of each of `types`, and for each it does not, why.
    pub(crate) fn read(
        ctx: &Ctx<'_>,
        project: &Project,
        types: &[String],
    ) -> (Documented, Vec<UncheckedView>) {
        let pins = std::fs::read_to_string(project.lock())
            .ok()
            .and_then(|t| lock::parse(&t).ok());
        let mut out = Documented::default();
        let mut left = Vec::new();
        for ty in types {
            let pinned = pins
                .as_ref()
                .and_then(|l| l.modules.get(&Source::parse(ty).map(|s| s.to_string())?))
                .map(|p| p.version.clone());
            match schema(ctx, ty, pinned.as_deref()) {
                Ok(s) => {
                    out.schemas.insert(ty.clone(), s);
                }
                Err(why) => left.push(UncheckedView {
                    ty: ty.clone(),
                    why,
                }),
            }
        }
        (out, left)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.schemas.is_empty()
    }
}

fn schema(ctx: &Ctx<'_>, ty: &str, pinned: Option<&str>) -> Result<Schema, String> {
    let src = Source::parse(ty).ok_or("not a module name this doze can look up")?;
    let held = fetch::held(ctx, &src).ok_or("no documentation on this machine")?;
    if pinned.is_some_and(|v| !held.index.releases.contains_key(v)) {
        return Err("the documentation here is older than the release doze.lock pins".into());
    }
    held.meta
        .map(|m| m.schema())
        .ok_or_else(|| "no documentation on this machine".to_owned())
}
