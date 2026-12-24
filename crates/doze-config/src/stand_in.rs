//! What an expression is taken as when it reads something nobody has answered for: the `url` of a shared container in
//! a load that asks nobody (the shape pass, `doze lint`). The url itself is an unknown value there, so an expression that
//! takes it apart (`split("/", container.db.url)[3]`) evaluates to an unknown one and is no mistake. A block's argument
//! cannot be unknown, though: it is decoded into text. So each unknown string becomes the expression's own text, with the
//! values that are known filled in: `"${container.db.url}?pool=${var.pool}"` is `${container.db.url}?pool=5`. An edit to
//! it is then an edit to the block, as `doze up` has to see.

use crate::refs::{Step, Traversal, variables};
use crate::render::render_value;
use doze_hcl::Value;
use doze_hcl::convert::convert;
use doze_hcl::eval::{Context, Evaluator};
use doze_hcl::syntax::Source;
use doze_hcl::types::Type;
use doze_hcl::value::quote::go_quote;
use hcl_edit::Span;
use hcl_edit::expr::{Expression as E, Object, ObjectKey};
use hcl_edit::template::{Element, Template};

/// `v`, which `expr` evaluated to, with every unknown in it settled; `want` is the type it is to have, where that is
/// known.
pub(crate) fn settle(v: Value, expr: &E, src: &Source, ctx: &Context<'_>, want: &Type) -> Value {
    if v.is_wholly_known() {
        return v;
    }
    Settle { src, ctx }.value(v, expr, want)
}

/// Whether `expr` reads something nobody has answered for.
pub(crate) fn reads_one(expr: &E, src: &Source, ctx: &Context<'_>) -> bool {
    variables(expr, src)
        .iter()
        .any(|t| value_of(t, ctx).is_some_and(|v| !v.is_wholly_known()))
}

/// The value a traversal leads to, when it leads to one.
pub(crate) fn value_of<'c>(t: &Traversal, ctx: &'c Context<'_>) -> Option<&'c Value> {
    let mut v = ctx.get(&t.root)?;
    for step in &t.steps {
        let (Step::Attr(name) | Step::Index(name)) = step;
        v = match v {
            Value::Object(m) | Value::Map(_, m) => m.get(name)?,
            Value::Tuple(vs) | Value::List(_, vs) => vs.get(name.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(v)
}

/// The template an expression is, if it is one.
pub(crate) fn template_of(e: &E) -> Option<&Template> {
    match e {
        E::StringTemplate(t) => Some(t),
        E::HeredocTemplate(h) => Some(&h.template),
        _ => None,
    }
}

/// An expression's text in the file.
pub(crate) fn text_of<'s>(node: &impl Span, src: &'s Source) -> &'s str {
    node.span()
        .and_then(|s| src.text().get(s))
        .unwrap_or("…")
        .trim()
}

/// The value written for `key` in an object.
pub(crate) fn member<'o>(o: &'o Object, key: &str) -> Option<&'o E> {
    o.iter()
        .find(|(k, _)| match k {
            ObjectKey::Ident(i) => i.as_str() == key,
            ObjectKey::Expression(E::Variable(v)) => v.as_str() == key,
            ObjectKey::Expression(E::String(s)) => s.value() == key,
            ObjectKey::Expression(_) => false,
        })
        .map(|(_, v)| v.expr())
}

/// The argument of a probe function's call (`http("/up")`), and the function's name: `v` is what it gave.
pub(crate) fn probe_of<'e>(e: &'e E, v: &Value) -> Option<(&'e str, &'e E)> {
    let E::FuncCall(f) = e else { return None };
    let gives = |t: &Type| matches!(t, Type::Object(o) if o.attrs.contains_key("arg"));
    gives(&v.ty())
        .then(|| f.args.iter().next())?
        .map(|arg| (f.name.name.as_str(), arg))
}

struct Settle<'x, 'c> {
    src: &'x Source,
    ctx: &'x Context<'c>,
}

impl Settle<'_, '_> {
    fn value(&self, v: Value, e: &E, want: &Type) -> Value {
        if v.is_wholly_known() {
            return v;
        }
        if let E::Parenthesis(p) = e {
            return self.value(v, p.inner(), want);
        }
        let inner = match want {
            Type::List(t) | Type::Set(t) | Type::Map(t) => t,
            _ => &Type::Dynamic,
        };
        let each = |vs: Vec<Value>| -> Vec<Value> {
            let mut written = match e {
                E::Array(a) if a.len() == vs.len() => a.iter().collect::<Vec<_>>(),
                _ => Vec::new(),
            }
            .into_iter();
            vs.into_iter()
                .map(|v| self.value(v, written.next().unwrap_or(e), inner))
                .collect()
        };
        match v {
            Value::Tuple(vs) => Value::Tuple(each(vs)),
            Value::List(t, vs) => Value::List(t, each(vs)),
            Value::Set(t, vs) => Value::Set(t, each(vs)),
            Value::Map(t, m) => Value::Map(t, self.members(m, e, inner)),
            Value::Object(m) => Value::Object(self.members(m, e, inner)),
            Value::Unknown(..) => match probe_of(e, &v) {
                Some((kind, arg)) => self.probe(kind, arg),
                None => self.unknown(&v.ty(), e, want),
            },
            known => known,
        }
    }

    fn members(
        &self,
        m: std::collections::BTreeMap<String, Value>,
        e: &E,
        want: &Type,
    ) -> std::collections::BTreeMap<String, Value> {
        m.into_iter()
            .map(|(k, v)| {
                let written = match e {
                    E::Object(o) => member(o, &k).unwrap_or(e),
                    _ => e,
                };
                let v = self.value(v, written, want);
                (k, v)
            })
            .collect()
    }

    /// A probe whose argument is unknown: a path is still a path.
    fn probe(&self, kind: &str, arg: &E) -> Value {
        let mut text = self.text(arg);
        if kind == "http" && !text.starts_with('/') {
            text.insert(0, '/');
        }
        let member = |k: &str, v: &str| (k.to_owned(), Value::string(v));
        Value::Object([member("arg", &text), member("kind", kind)].into())
    }

    /// An unknown value of type `ty`, or of the one wanted where the type is unknown too.
    fn unknown(&self, ty: &Type, e: &E, want: &Type) -> Value {
        match (ty, want) {
            (Type::Dynamic, want) if !matches!(want, Type::Dynamic) => {
                self.unknown(want, e, &Type::Dynamic)
            }
            (Type::Number | Type::Bool, Type::String) => Value::string(&self.text(e)),
            (Type::Number, _) => Value::int(0),
            (Type::Bool, _) => Value::Bool(false),
            (Type::List(t) | Type::Set(t), _) => {
                Value::List((**t).clone(), vec![self.unknown(t, e, t)])
            }
            (Type::Map(t), _) => Value::Map((**t).clone(), Default::default()),
            _ => Value::string(&self.text(e)),
        }
    }

    /// The text of `e`, its known values filled in.
    fn text(&self, e: &E) -> String {
        let Some(t) = template_of(e) else {
            return self.filled(e);
        };
        t.iter()
            .map(|part| match part {
                Element::Literal(l) => l.value().clone(),
                Element::Interpolation(i) => {
                    let (v, ds) = Evaluator::new(self.src).eval(&i.expr, self.ctx);
                    let known = (!ds.has_errors() && v.is_wholly_known())
                        .then(|| convert(&v, &Type::String).ok())
                        .flatten();
                    match known.as_ref().and_then(Value::as_str) {
                        Some(s) => s.to_owned(),
                        None => format!("${{{}}}", self.filled(&i.expr)),
                    }
                }
                Element::Directive(d) => text_of(d.as_ref(), self.src).to_owned(),
            })
            .collect()
    }

    /// The source of `e`, with each reference to a known value replaced by the value.
    fn filled(&self, e: &E) -> String {
        let Some(span) = e.span() else {
            return text_of(e, self.src).to_owned();
        };
        let mut out = String::new();
        let mut at = span.start;
        for t in variables(e, self.src) {
            let (from, to) = (t.range.start.byte as usize, t.range.end.byte as usize);
            let known = value_of(&t, self.ctx).filter(|v| v.is_wholly_known());
            let (Some(v), Some(before)) = (known, self.src.text().get(at..from)) else {
                continue;
            };
            out.push_str(before);
            match v {
                Value::String(s) => out.push_str(&go_quote(s)),
                other => out.push_str(&render_value(other)),
            }
            at = to;
        }
        out.push_str(self.src.text().get(at..span.end).unwrap_or_default());
        out.trim().to_owned()
    }
}
