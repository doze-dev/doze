//! Module and app bodies, decoded in dependency order so that each sees what it references (Go's
//! `loader.evaluate` and `instanceDeps`).

use crate::deps::{depends_on_gone, parse_after, portless_url, resolve, self_reference};
use crate::error::{Result, diag_error, pos_err};
use crate::load::{Declared, Loader, Pending, Probes};
use crate::model::{Condition, Config, Dependency, Kind, Spec};
use crate::refs::referenced;
use doze_hcl::Value;
use doze_order::{Distinct, Keyed};
use std::collections::{BTreeMap, BTreeSet};

impl<'a> Loader<'a, '_> {
    pub(crate) fn evaluate(
        &mut self,
        cfg: &mut Config,
        pending: &mut [Pending<'a>],
        known: &Declared,
    ) -> Result<()> {
        for p in pending.iter() {
            self.instance_deps(cfg, p, known)?;
        }
        let order = self.topo_order(cfg, pending)?;
        self.check_disabled(cfg, pending)?;
        self.set_var("module", Value::Object(BTreeMap::new()));
        self.set_var("app", Value::Object(BTreeMap::new()));
        let stand_ins = if self.shape {
            crate::shape::referenced_module_attrs(self.files)
        } else {
            BTreeMap::new()
        };
        for i in order {
            let Some(p) = pending.get(i) else { continue };
            let shown = self.note_secrets(&p.body, p.stamp.as_ref(), false);
            if let Some(inst) = cfg.instances.get_mut(p.idx) {
                inst.shown = shown;
            }
            let attrs = if p.module.is_none() {
                // The shape pass: no module to decode the body for, but its print, for the block's fingerprint.
                let print = self.in_ctx(p.stamp.as_ref(), Probes::No, |ctx| {
                    crate::module_body::print(&p.remain, ctx)
                });
                if let Some(inst) = cfg.instances.get_mut(p.idx) {
                    inst.body_print = print;
                    inst.body_blocks = crate::module_body::named_blocks(&p.remain);
                }
                self.check_arguments(cfg, p)?;
                let inst = cfg.instances.get(p.idx).cloned().unwrap_or_default();
                crate::shape::stand_in(&inst, stand_ins.get(&inst.name))
            } else {
                self.decode_body(cfg, p)?;
                crate::attrs::attributes_for(cfg, self.opts.modules, p.idx)
            };
            let Some(inst) = cfg.instances.get(p.idx) else {
                continue;
            };
            let (kind, name) = (inst.kind().as_str(), inst.name.clone());
            self.publish(kind, &name, attrs);
        }
        Ok(())
    }

    /// Go's `instanceDeps`: what the body references and what `after` names, as dependencies.
    fn instance_deps(&self, cfg: &mut Config, p: &Pending<'a>, known: &Declared) -> Result<()> {
        let files = self.files;
        let Some(inst) = cfg.instances.get(p.idx) else {
            return Ok(());
        };
        let (me, title) = (inst.name.clone(), inst.title());
        let mut order: Vec<String> = Vec::new();
        let mut cond: BTreeMap<String, Condition> = BTreeMap::new();
        let mut refs = Vec::new();
        let mut quotes = crate::quotes::Quotes::new();
        let mut edge = |name: &str, order: &mut Vec<String>| {
            if name != me && !cond.contains_key(name) {
                order.push(name.to_owned());
                cond.insert(name.to_owned(), Condition::Healthy);
            }
        };
        let file = p.body.file_name().to_owned();
        for t in referenced(&p.body) {
            let Some(r) = resolve(files, known, &file, &t)? else {
                continue;
            };
            if r.name == me {
                return Err(self_reference(files, &title, &file, &t));
            }
            portless_url(files, cfg, &file, &r, &t)?;
            edge(&r.name, &mut order);
            crate::quotes::reference(&mut quotes, files, &file, &t, &r);
            refs.push(r);
        }
        let mut after = Vec::new();
        let mut waits = BTreeMap::new();
        if let Some(a) = &p.after {
            (after, waits) = parse_after(files, a, known)?;
            crate::quotes::after(&mut quotes, a, &after);
            for r in &after {
                edge(&r.name, &mut order);
            }
        }
        cond.extend(waits);
        if let Some(a) = &p.depends_on {
            return Err(depends_on_gone(files, &title, &p.explicit, a, known));
        }
        let Some(inst) = cfg.instances.get_mut(p.idx) else {
            return Ok(());
        };
        inst.refs = refs;
        inst.after = after;
        inst.quotes = quotes;
        inst.deps = order
            .into_iter()
            .map(|n| Dependency {
                condition: cond.get(&n).copied().unwrap_or_default(),
                name: n,
            })
            .collect();
        Ok(())
    }

    /// Go's `topoOrder`: a depth-first order of the pending blocks (indexes into `pending`), walked
    /// with a stack of its own so that a long chain cannot overflow.
    fn topo_order(&self, cfg: &Config, pending: &[Pending<'a>]) -> Result<Vec<usize>> {
        let name_of = |i: usize| {
            pending
                .get(i)
                .and_then(|p| cfg.instances.get(p.idx))
                .map(|inst| inst.name.as_str())
                .unwrap_or("")
        };
        let by_name: BTreeMap<&str, usize> = (0..pending.len()).map(|i| (name_of(i), i)).keyed();
        let deps_of = |i: usize| -> Vec<usize> {
            pending
                .get(i)
                .and_then(|p| cfg.instances.get(p.idx))
                .map(|inst| {
                    inst.deps
                        .iter()
                        .filter_map(|d| by_name.get(d.name.as_str()).copied())
                        .collect()
                })
                .unwrap_or_default()
        };
        // 0 unvisited, 1 on the path, 2 done.
        let mut state = vec![0u8; pending.len()];
        let mut order = Vec::new();
        for root in 0..pending.len() {
            if state.get(root) == Some(&2) {
                continue;
            }
            let mut path: Vec<(usize, Vec<usize>, usize)> = vec![(root, deps_of(root), 0)];
            if let Some(s) = state.get_mut(root) {
                *s = 1;
            }
            while let Some((i, deps, next)) = path.last_mut() {
                let i = *i;
                let Some(&j) = deps.get(*next) else {
                    path.pop();
                    if let Some(s) = state.get_mut(i) {
                        *s = 2;
                    }
                    order.push(i);
                    continue;
                };
                *next += 1;
                match state.get(j) {
                    Some(2) => {}
                    Some(1) => {
                        let mut cycle: Vec<&str> = path.iter().map(|(k, ..)| name_of(*k)).collect();
                        cycle.push(name_of(j));
                        let at = pending.get(j).map(|p| p.def.clone()).unwrap_or_default();
                        return Err(pos_err(
                            self.files,
                            &at,
                            "dependency cycle between instances",
                            cycle.join(" → "),
                        ));
                    }
                    _ => {
                        if let Some(s) = state.get_mut(j) {
                            *s = 1;
                        }
                        path.push((j, deps_of(j), 0));
                    }
                }
            }
        }
        Ok(order)
    }

    fn check_disabled(&self, cfg: &Config, pending: &[Pending<'a>]) -> Result<()> {
        let off: BTreeSet<&str> = pending
            .iter()
            .filter_map(|q| cfg.instances.get(q.idx))
            .filter(|o| !o.enabled)
            .map(|o| o.name.as_str())
            .distinct();
        for p in pending {
            let Some(inst) = cfg.instances.get(p.idx).filter(|i| i.enabled) else {
                continue;
            };
            if let Some(d) = inst.deps.iter().find(|d| off.contains(d.name.as_str())) {
                let q = doze_hcl::value::quote::go_quote;
                return Err(pos_err(
                    self.files,
                    &p.def,
                    format!(
                        "{} depends on {}, which is disabled",
                        inst.title(),
                        q(&d.name)
                    ),
                    format!(
                        "enable {}, or disable {} as well",
                        q(&d.name),
                        q(&inst.name)
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Go's `decodeBody`: an app's command, or a module's body as written.
    fn decode_body(&self, cfg: &mut Config, p: &Pending<'a>) -> Result<()> {
        let files = self.files;
        let Some(inst) = cfg.instances.get(p.idx) else {
            return Ok(());
        };
        let (title, port, kind) = (inst.title(), inst.port, inst.kind());
        let spec = if kind == Kind::App {
            let mut c = self
                .in_ctx(p.stamp.as_ref(), Probes::Inner, |ctx| {
                    crate::command::decode_app(&p.remain, ctx, &p.base_dir)
                })
                .map_err(|e| crate::command::decode_error(files, e, &p.def, &title))?;
            crate::command::bind_port(&mut c, port)
                .map_err(|e| pos_err(files, &p.def, format!("{title}: {e}"), ""))?;
            crate::command::apply_defaults(&mut c, &cfg.defaults.commands, &p.body);
            Spec::Command(Box::new(c))
        } else {
            let (b, ds) = self.in_ctx(p.stamp.as_ref(), Probes::No, |ctx| {
                crate::module_body::decode(&p.remain, ctx)
            });
            if ds.has_errors() {
                return Err(diag_error(files, ds));
            }
            self.check_arguments(cfg, p)?;
            Spec::Module(b)
        };
        let Some(inst) = cfg.instances.get_mut(p.idx) else {
            return Ok(());
        };
        inst.spec = spec;
        self.check_sleep(cfg, p)
    }

    /// A module doze does not sit in front of cannot sleep.
    fn check_sleep(&self, cfg: &Config, p: &Pending<'a>) -> Result<()> {
        let Some(inst) = cfg.instances.get(p.idx) else {
            return Ok(());
        };
        if inst.kind() != Kind::Module
            || !inst.sleep.set
            || inst.sleep.never
            || !p.module.as_ref().is_some_and(|m| m.supervised)
        {
            return Ok(());
        }
        let at = p.sleep_at.clone().unwrap_or_else(|| p.def.clone());
        Err(pos_err(
            self.files,
            &at,
            format!(
                "{} can't sleep: doze doesn't sit in front of it, so nothing would wake it",
                inst.title()
            ),
            "delete sleep, or set sleep = \"never\"",
        ))
    }
}
