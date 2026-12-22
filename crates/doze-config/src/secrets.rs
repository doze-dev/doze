//! Which variables and locals carry a `sensitive` variable's value, so that nothing doze prints shows it: an output
//! that reads one is sensitive too, as if it said so itself, and an error about a sensitive variable's value does not
//! quote the value.

use crate::body::Block;
use crate::refs;
use doze_hcl::decode::Attr;
use std::collections::BTreeSet;

/// The names whose values are secret.
#[derive(Debug, Default)]
pub(crate) struct Secrets {
    vars: BTreeSet<String>,
    locals: BTreeSet<String>,
}

impl Secrets {
    /// `vars` are the variables declared `sensitive = true`; a local is secret when it reads a secret variable or
    /// another secret local, however far back.
    pub(crate) fn new(vars: BTreeSet<String>, locals: &[Block<'_>]) -> Secrets {
        let mut s = Secrets {
            vars,
            locals: BTreeSet::new(),
        };
        let mut reads: Vec<(String, Vec<refs::Traversal>)> = Vec::new();
        for b in locals {
            for (name, a) in b.body.just_attributes().0 {
                reads.push((name, refs::variables(a.expr, a.src)));
            }
        }
        loop {
            let before = s.locals.len();
            for (name, ts) in &reads {
                if ts.iter().any(|t| s.is_secret(t)) {
                    s.locals.insert(name.clone());
                }
            }
            if s.locals.len() == before {
                return s;
            }
        }
    }

    /// Whether the expression reads a secret.
    pub(crate) fn reads(&self, a: &Attr<'_>) -> bool {
        refs::variables(a.expr, a.src)
            .iter()
            .any(|t| self.is_secret(t))
    }

    /// Whether the traversal reads a secret. One that names no variable (`var` whole, `var[local.k]`, a `for` over
    /// `var`) may read any of them, so it is secret when any is.
    fn is_secret(&self, t: &refs::Traversal) -> bool {
        let names = match t.root.as_str() {
            "var" => &self.vars,
            "local" => &self.locals,
            _ => return false,
        };
        match t.steps.first() {
            Some(refs::Step::Attr(n) | refs::Step::Index(n)) => names.contains(n),
            None => !names.is_empty(),
        }
    }
}
