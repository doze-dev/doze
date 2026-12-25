//! The modules a stack uses, as far as this machine's own copies tell, so doze.hcl can be checked without running a
//! module, fetching one or touching the lock: each module's arguments and default port from its documentation, and the
//! engine majors it serves from doze.lock's pin or the signed index. The documentation describes the registry's newest
//! release; when doze.lock pins one this machine has no index entry for, the documentation is older than the pin and
//! its arguments are not used.

use crate::cmd::fetch;
use crate::ctx::Ctx;
use crate::lock::{self, Pin};
use crate::project::Project;
use crate::registry::source::Source;
use doze_control::UncheckedView;
use doze_module_proto::msg::hello::Schema;
use doze_order::Order;
use std::collections::BTreeMap;

/// Module types to what is known of each. What is not known is not checked: it never refuses anything.
#[derive(Debug, Default)]
pub(crate) struct Documented {
    modules: BTreeMap<String, Known>,
}

#[derive(Debug, Default)]
struct Known {
    schema: Option<Schema>,
    default_port: u16,
    served: Served,
}

/// The engine majors a module serves, and who says so.
#[derive(Debug, Default)]
enum Served {
    /// Nobody, or a module with no engine version of its own: any version passes and none is required.
    #[default]
    Any,
    /// The build doze.lock pins.
    Pinned(Source, Pin),
    /// The releases in this machine's copy of the index.
    Released(Vec<String>),
}

impl Served {
    fn majors(&self) -> &[String] {
        match self {
            Served::Any => &[],
            Served::Pinned(_, pin) => &pin.engines,
            Served::Released(majors) => majors,
        }
    }
}

impl doze_config::Modules for Documented {
    fn lookup(&self, _ty: &str, _version: &str) -> Option<doze_config::ModuleInfo> {
        None
    }

    /// A type with no default port here is not asked for one: what it listens on is not known offline.
    fn cached(&self, ty: &str) -> Option<doze_config::ModuleInfo> {
        self.modules.get(ty).map(|k| doze_config::ModuleInfo {
            versionless: k.served.majors().is_empty(),
            default_port: k.default_port,
            supervised: k.default_port == 0,
        })
    }

    fn names(&self) -> Vec<String> {
        Vec::new()
    }

    fn check_support(&self, ty: &str, version: &str) -> Result<(), String> {
        let Some(known) = self.modules.get(ty) else {
            return Ok(());
        };
        let majors = known.served.majors();
        let serves = |v: &String| version == v.as_str() || version.starts_with(&format!("{v}."));
        if majors.is_empty() || majors.iter().any(serves) {
            return Ok(());
        }
        // The shape pass calls a block with no version "builtin"; a module with engine majors needs one.
        if version == "builtin" {
            let newest = majors.last().map_or("", String::as_str);
            return Err(format!(
                "{ty}: missing required \"version\"; add e.g. version = {newest}"
            ));
        }
        let major = version.split('.').next().unwrap_or(version);
        Err(match &known.served {
            Served::Pinned(src, pin) => doze_fetch::modules::needs_newer(src, major, pin),
            _ => format!(
                "{ty} {version:?}: no release of the {ty} module this machine knows of serves {major} (it serves {}); doze lint --modules asks the registry",
                majors.join(", ")
            ),
        })
    }

    fn arguments(&self, ty: &str, _version: &str) -> Option<Schema> {
        self.modules.get(ty)?.schema.clone()
    }
}

impl Documented {
    /// What this machine knows of each of `types`, and for each whose arguments it cannot check, why.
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
            let Some(src) = Source::parse(ty) else {
                left.push(unchecked(ty, "not a module name this doze can look up"));
                continue;
            };
            let pin = pins
                .as_ref()
                .and_then(|l| l.modules.get(&src.to_string()))
                .cloned();
            let held = fetch::held(ctx, &src);
            let meta = held.as_ref().and_then(|m| m.meta.as_ref());
            let older = held.as_ref().is_some_and(|m| {
                pin.as_ref()
                    .is_some_and(|p| !m.index.releases.contains_key(&p.version))
            });
            let schema = match meta {
                None => Err("no documentation on this machine"),
                Some(_) if older => {
                    Err("the documentation here is older than the release doze.lock pins")
                }
                Some(m) => Ok(m.schema()),
            };
            let known = Known {
                default_port: meta.and_then(|m| m.port).unwrap_or(0),
                served: served(ctx, src, pin),
                schema: schema.map_err(|why| left.push(unchecked(ty, why))).ok(),
            };
            out.modules.insert(ty.clone(), known);
        }
        (out, left)
    }
}

fn unchecked(ty: &str, why: &str) -> UncheckedView {
    UncheckedView {
        ty: ty.to_owned(),
        why: why.to_owned(),
    }
}

/// The pin speaks for itself; without one, every release this machine's index lists.
fn served(ctx: &Ctx<'_>, src: Source, pin: Option<Pin>) -> Served {
    if let Some(pin) = pin {
        return Served::Pinned(src, pin);
    }
    let Some((index, _)) = fetch::held_index(ctx, &src) else {
        return Served::Any;
    };
    // A release that names no engine serves any version.
    if index.releases.values().any(|r| r.engines.is_empty()) {
        return Served::Any;
    }
    let mut majors: Vec<String> = index
        .releases
        .values()
        .flat_map(|r| r.engines.iter().cloned())
        .collect();
    majors.order_by(|a, b| doze_module_proto::version::compare(a, b));
    majors.dedup();
    Served::Released(majors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use doze_config::Modules;

    /// Real documentation does not list `version` as required, so the majors say it: none, and none is asked for.
    #[test]
    fn a_missing_version_is_refused_where_the_module_has_engine_majors() {
        let known = |served| Known {
            served,
            ..Known::default()
        };
        let docs = Documented {
            modules: BTreeMap::from([
                (
                    "valkey".into(),
                    known(Served::Released(vec!["8".into(), "9".into()])),
                ),
                ("aws".into(), known(Served::Any)),
            ]),
        };
        assert_eq!(
            docs.check_support("valkey", "builtin"),
            Err("valkey: missing required \"version\"; add e.g. version = 9".into())
        );
        assert_eq!(docs.check_support("valkey", "9.1.1"), Ok(()));
        assert_eq!(docs.check_support("aws", "builtin"), Ok(()));
    }
}
