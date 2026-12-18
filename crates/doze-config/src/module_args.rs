//! A module block's own arguments, checked against the schema the module declares for them, with the position of what
//! is wrong: an argument or block the module does not take (with the nearest name it does), a value of the wrong type,
//! an argument it requires and the block leaves out. Where no schema is known (`Modules::arguments` says none), the
//! block is not checked here and the module's own decode says what it finds when it runs.
//!
//! The schema comes from the module's manifest (the daemon) or from its documentation on this machine (lint); the
//! second is not complete: it names no blocks inside a block, so a block's own sub-blocks are never called unknown.
//! Engine versions (`since`, `until`) are the module's to enforce and are not read here.

use crate::body::Body;
use crate::error::{At, Result, diag_error, levenshtein};
use crate::load::{Loader, Pending, Probes};
use crate::model::{Config, Kind};
use crate::refs::variables;
use doze_hcl::Value;
use doze_hcl::diag::{Diagnostic, Diagnostics, Range};
use doze_hcl::eval::Context;
use doze_hcl::syntax::Source;
use doze_hcl::value::quote::go_quote;
use doze_module_proto::msg::hello::{BlockSchema, Schema, Type};
use hcl_edit::Span as _;
use hcl_edit::structure::Body as Syntax;
use std::collections::BTreeSet;

impl<'a> Loader<'a, '_> {
    /// Checks the arguments of module block `p` against its module's schema, when the catalog knows one.
    pub(crate) fn check_arguments(&self, cfg: &Config, p: &Pending<'a>) -> Result<()> {
        let Some(inst) = cfg
            .instances
            .get(p.idx)
            .filter(|i| i.kind() == Kind::Module)
        else {
            return Ok(());
        };
        let Some(schema) = self.opts.modules.arguments(&inst.ty, &inst.version) else {
            return Ok(());
        };
        let ds = self.in_ctx(p.stamp.as_ref(), Probes::No, |ctx| {
            let mut check = Check {
                ctx,
                stand_ins: self.shape,
                ds: Diagnostics::default(),
            };
            check.block(&p.remain, &schema, &p.def);
            check.ds
        });
        if ds.has_errors() {
            return Err(diag_error(self.files, ds));
        }
        Ok(())
    }
}

/// One file's share of a block's body.
#[derive(Clone, Copy)]
struct Part<'p> {
    syntax: &'p Syntax,
    src: &'p Source,
    file: &'p str,
}

impl Part<'_> {
    fn range(&self, span: Option<std::ops::Range<usize>>) -> Range {
        span.map(|s| self.src.range(s)).unwrap_or_default()
    }

    fn error(&self, summary: &str, detail: String, at: Range) -> Diagnostic {
        Diagnostic::error(summary, detail, at).in_file(self.file)
    }
}

struct Check<'x, 'y> {
    ctx: &'x Context<'y>,
    /// The shape pass: what a module, app, service or task publishes is a stand-in there, not its real value.
    stand_ins: bool,
    ds: Diagnostics,
}

impl Check<'_, '_> {
    /// The block `body` (the same block, in each file that has a part of it) against `schema`. `def` is where the
    /// block is, for what it leaves out.
    fn block(&mut self, body: &Body<'_>, schema: &Schema, def: &At) {
        let base = body.base();
        let mut written = BTreeSet::new();
        for (syntax, src, file) in base.syntax() {
            let part = Part { syntax, src, file };
            self.part(part, schema, &|n| base.took(n), &mut written, None);
        }
        self.required(schema, &written, &|n| base.took(n), def);
    }

    fn part(
        &mut self,
        part: Part<'_>,
        schema: &Schema,
        took: &dyn Fn(&str) -> bool,
        written: &mut BTreeSet<String>,
        labels: Option<&[String]>,
    ) {
        for a in part.syntax.attributes() {
            let name = a.key.as_str();
            if took(name) {
                continue;
            }
            written.insert(name.to_owned());
            let Some(attr) = schema.attrs.iter().find(|s| s.name == name) else {
                // A label may be written as an argument, and a block as a list of objects: the module reads both.
                if !labels.is_some_and(|l| l.iter().any(|l| l == name))
                    && !self.blocks_as_list(part, schema, name, &a.value)
                {
                    let at = part.range(a.key.span());
                    self.unknown_argument(part, schema, name, at);
                }
                continue;
            };
            self.value(part, name, &attr.ty, &a.value);
        }
        for b in part.syntax.blocks() {
            let ty = b.ident.as_str();
            let ident = part.range(b.ident.span());
            let last = b.labels.last().and_then(|l| l.span()).or(b.ident.span());
            let def = At::new(part.file, Range::between(ident, part.range(last)));
            match schema.blocks.iter().find(|s| s.name == ty) {
                Some(known) => self.nested(part, known, b, &def),
                // A block inside a block may have blocks of its own that the schema in hand does not list.
                None if labels.is_some() => {}
                None => self.unknown_block(part, schema, ty, ident),
            }
        }
    }

    fn nested(
        &mut self,
        part: Part<'_>,
        known: &BlockSchema,
        b: &hcl_edit::structure::Block,
        def: &At,
    ) {
        let (has, takes) = (!b.labels.is_empty(), !known.labels.is_empty());
        let labelled = has
            || b.body
                .attributes()
                .any(|a| known.labels.iter().any(|l| l == a.key.as_str()));
        if (has && !takes) || (takes && !labelled) {
            let detail = if takes {
                format!(
                    "A {} block is written with a label ({}).",
                    known.name,
                    known.labels.join(", ")
                )
            } else {
                format!("A {} block takes no label.", known.name)
            };
            self.ds
                .push(part.error("Wrong number of labels", detail, def.range));
        }
        let inner = Part {
            syntax: &b.body,
            src: part.src,
            file: part.file,
        };
        let mut written = BTreeSet::new();
        self.part(
            inner,
            &known.schema,
            &|_| false,
            &mut written,
            Some(&known.labels),
        );
        self.required(&known.schema, &written, &|_| false, def);
    }

    fn required(
        &mut self,
        schema: &Schema,
        written: &BTreeSet<String>,
        took: &dyn Fn(&str) -> bool,
        def: &At,
    ) {
        for a in schema.attrs.iter().filter(|a| a.required) {
            if written.contains(&a.name) || took(&a.name) {
                continue;
            }
            self.ds.push(
                Diagnostic::error(
                    "Missing required argument",
                    format!(
                        "The argument {} is required, but no definition was found.",
                        go_quote(&a.name)
                    ),
                    def.range,
                )
                .in_file(&def.file),
            );
        }
    }

    fn unknown_argument(&mut self, part: Part<'_>, schema: &Schema, name: &str, at: Range) {
        let hint = match nearest(name, schema.attrs.iter().map(|a| a.name.as_str())) {
            Some(near) => format!(" Did you mean {}?", go_quote(near)),
            None if schema.blocks.iter().any(|b| b.name == name) => {
                format!(
                    " Did you mean to define a block of type {}?",
                    go_quote(name)
                )
            }
            None => String::new(),
        };
        let detail = format!(
            "An argument named {} is not expected here.{hint}",
            go_quote(name)
        );
        self.ds.push(part.error("Unsupported argument", detail, at));
    }

    fn unknown_block(&mut self, part: Part<'_>, schema: &Schema, ty: &str, at: Range) {
        let hint = match nearest(ty, schema.blocks.iter().map(|b| b.name.as_str())) {
            Some(near) => format!(" Did you mean {}?", go_quote(near)),
            None if schema.attrs.iter().any(|a| a.name == ty) => format!(
                " Did you mean to define argument {}? If so, use the equals sign to assign it a value.",
                go_quote(ty)
            ),
            None => String::new(),
        };
        let detail = format!(
            "Blocks of type {} are not expected here.{hint}",
            go_quote(ty)
        );
        self.ds
            .push(part.error("Unsupported block type", detail, at));
    }

    fn blocks_as_list(
        &self,
        part: Part<'_>,
        schema: &Schema,
        name: &str,
        expr: &hcl_edit::expr::Expression,
    ) -> bool {
        if !schema.blocks.iter().any(|b| b.name == name) {
            return false;
        }
        let (v, ds) = crate::eval::eval_expr(expr, part.src, part.file, self.ctx);
        !ds.has_errors() && matches!(v, Value::Tuple(_) | Value::List(..))
    }

    fn value(&mut self, part: Part<'_>, name: &str, ty: &Type, expr: &hcl_edit::expr::Expression) {
        if matches!(ty, Type::Any) || self.stand_in(expr, part.src) {
            return;
        }
        let (v, ds) = crate::eval::eval_expr(expr, part.src, part.file, self.ctx);
        if ds.has_errors() {
            return;
        }
        if let Some(found) = mismatch(ty, &v, "") {
            let detail = format!(
                "The argument {} takes {}, but {found}.",
                go_quote(name),
                describe(ty)
            );
            let at = part.range(expr.span());
            self.ds.push(part.error("Incorrect value type", detail, at));
        }
    }

    /// Whether `expr` reads something the shape pass can only stand in for.
    fn stand_in(&self, expr: &hcl_edit::expr::Expression, src: &Source) -> bool {
        self.stand_ins
            && variables(expr, src).iter().any(|t| {
                matches!(
                    t.root.as_str(),
                    "module" | "app" | "service" | "task" | "container"
                )
            })
    }
}

/// The name in `known` nearest to `name`, within two edits and not the whole word.
fn nearest<'k>(name: &str, known: impl Iterator<Item = &'k str>) -> Option<&'k str> {
    known
        .map(|k| (levenshtein(name, k), k))
        .filter(|(d, _)| *d <= 2 && *d < name.chars().count())
        .min_by_key(|(d, _)| *d)
        .map(|(_, k)| k)
}

fn describe(ty: &Type) -> String {
    match ty {
        Type::String => "a string".into(),
        Type::Number => "a number".into(),
        Type::Bool => "true or false".into(),
        Type::Any => "any value".into(),
        Type::List(t) => format!("a list of {}", plural(t)),
        Type::Map(t) => format!("an object of {}", plural(t)),
    }
}

fn plural(ty: &Type) -> String {
    match ty {
        Type::String => "strings".into(),
        Type::Number => "numbers".into(),
        Type::Bool => "true or false values".into(),
        Type::Any => "any values".into(),
        Type::List(t) => format!("lists of {}", plural(t)),
        Type::Map(t) => format!("objects of {}", plural(t)),
    }
}

fn found(v: &Value) -> &'static str {
    match v {
        Value::Bool(_) => "true or false",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::List(..) | Value::Set(..) | Value::Tuple(_) => "a list",
        Value::Map(..) | Value::Object(_) => "an object",
        Value::Null(_) | Value::Unknown(..) => "empty",
    }
}

/// What is wrong with `v` as a `ty`, said as "<where> is <what>"; none when it fits (a null is the argument left out).
fn mismatch(ty: &Type, v: &Value, at: &str) -> Option<String> {
    let here = if at.is_empty() {
        "it".to_owned()
    } else {
        format!("the value at {at}")
    };
    match (ty, v) {
        (Type::Any, _) | (_, Value::Null(_) | Value::Unknown(..)) => None,
        (Type::String, Value::String(_))
        | (Type::Number, Value::Number(_))
        | (Type::Bool, Value::Bool(_)) => None,
        (Type::List(t), Value::List(_, xs) | Value::Set(_, xs) | Value::Tuple(xs)) => xs
            .iter()
            .enumerate()
            .find_map(|(i, x)| mismatch(t, x, &format!("{at}[{i}]"))),
        (Type::Map(t), Value::Map(_, m) | Value::Object(m)) => {
            m.iter().find_map(|(k, x)| match (t.as_ref(), x) {
                // HCL turns a number or a bool into a map of strings, and modules read it so (a topic's config).
                (Type::String, Value::Number(_) | Value::Bool(_)) => None,
                _ => mismatch(t, x, &format!("{at}[{}]", go_quote(k))),
            })
        }
        _ => Some(format!("{here} is {}", found(v))),
    }
}
