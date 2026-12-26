//! Which variables, locals and blocks' `url`s carry a `sensitive` variable's value, so that nothing doze prints shows it: an output that reads one is sensitive too, as if it said so itself;
//! an error about a sensitive variable's value does not quote the value; and a block's text that reads one is shown as doze.hcl
//! writes it ([`crate::shown`]).

use crate::body::Block;
use crate::model::Ref;
use crate::refs;
use doze_hcl::decode::Attr;
use doze_hcl::syntax::Source;
use hcl_edit::expr::Expression;
use std::collections::BTreeSet;

/// The names whose values are secret.
#[derive(Debug, Default)]
pub(crate) struct Secrets {
    vars: BTreeSet<String>,
    locals: BTreeSet<String>,
    /// The blocks whose `url` reads one.
    urls: BTreeSet<Ref>,
}

impl Secrets {
    /// `vars` are the variables declared `sensitive = true`; a local is secret when it reads a secret variable or
    /// another secret local, however far back.
    pub(crate) fn new(vars: BTreeSet<String>, locals: &[Block<'_>]) -> Secrets {
        let mut s = Secrets {
            vars,
            locals: BTreeSet::new(),
            urls: BTreeSet::new(),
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

    /// The secret variables and locals, as doze.hcl refers to them.
    pub(crate) fn references(&self) -> impl Iterator<Item = (&'static str, &String)> {
        let vars = self.vars.iter().map(|n| ("var", n));
        vars.chain(self.locals.iter().map(|n| ("local", n)))
    }

    /// `block`'s `url` as `a` writes it: a secret when it reads one.
    pub(crate) fn note_url(&mut self, block: Ref, a: &Attr<'_>) {
        if self.reads(a) {
            self.urls.insert(block);
        }
    }

    /// Whether the expression reads a secret.
    pub(crate) fn reads(&self, a: &Attr<'_>) -> bool {
        self.read_by(a.expr, a.src)
    }

    /// [`Secrets::reads`], for an expression that is no whole attribute.
    pub(crate) fn read_by(&self, expr: &Expression, src: &Source) -> bool {
        refs::variables(expr, src).iter().any(|t| self.is_secret(t))
    }

    /// Whether the traversal reads a secret. One that names no variable (`var` whole, `var[local.k]`, a `for` over
    /// `var`) may read any of them, so it is secret when any is.
    pub(crate) fn is_secret(&self, t: &refs::Traversal) -> bool {
        // Read whole (`jsonencode(container.db)`), a block hands over its url with the rest.
        let whole_or_url = |n: usize| t.step(n).is_none_or(|attr| attr == crate::url::WORD);
        // One of its other ports has a `url` too: `container.queue.ports.web.url`.
        let of_a_port = t.step(1) == Some("ports") && whole_or_url(3);
        if (whole_or_url(1) || of_a_port)
            && self.urls.iter().any(|b| {
                b.kind.as_str() == t.root.as_str() && t.step(0).is_none_or(|name| name == b.name)
            })
        {
            return true;
        }
        let names = match t.root.as_str() {
            "var" => &self.vars,
            "local" => &self.locals,
            _ => return false,
        };
        match t.step(0) {
            Some(n) => names.contains(n),
            None => !names.is_empty(),
        }
    }
}
