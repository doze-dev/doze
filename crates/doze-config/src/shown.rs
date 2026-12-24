//! What is shown of a block's text that holds a secret: a `sensitive` variable's value, or the URL of this stack's part
//! of a shared container, which has its password in it. A command, an image, a download's address or a `url` that reads
//! one is shown as doze.hcl writes it (`redis-cli -a ${var.password}`), while what runs has the value.
//!
//! The loader notes each such text of a block, with how it is written; whoever shows one asks [`Shown::text`], which
//! also finds them inside other text (a message that quotes the command).

use crate::body::Body;
use crate::error::Error;
use crate::load::{Loader, Probes};
use crate::refs::variables;
use crate::secrets::Secrets;
use crate::stand_in::{member, probe_of, settle, template_of, text_of, value_of};
use doze_hcl::Value;
use doze_hcl::eval::{Context, Evaluator};
use doze_hcl::syntax::Source;
use doze_hcl::types::Type;
use doze_hcl::value::quote::go_quote;
use hcl_edit::expr::Expression as E;
use hcl_edit::structure::Body as Syntax;
use hcl_edit::template::{Element, Template};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// A secret shorter than this is only looked for as a whole text, or in quotes: anywhere else it would be found in
/// ordinary words.
const SHORT: usize = 4;

/// The secret texts of a block, and what is shown for each.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Shown {
    /// The text as it runs, and as doze.hcl writes it; the longest first, so a command is found before the password in
    /// it.
    texts: Vec<(String, String)>,
}

/// How many there are, and none of them.
impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Shown({})", self.texts.len())
    }
}

impl Shown {
    /// `text` with every secret in it as doze.hcl writes it.
    #[must_use]
    pub fn text<'t>(&self, text: &'t str) -> Cow<'t, str> {
        if self.texts.is_empty() {
            return Cow::Borrowed(text);
        }
        if let Some((_, written)) = self.texts.iter().find(|(secret, _)| secret == text) {
            return Cow::Owned(written.clone());
        }
        let mut out = String::new();
        let (mut rest, mut before) = (text, None);
        let mut found = false;
        while let Some(c) = rest.chars().next() {
            let hit = self.texts.iter().find_map(|(secret, written)| {
                let after = rest.strip_prefix(secret.as_str())?;
                let quoted = before == Some('"') && after.starts_with('"');
                (secret.len() >= SHORT || quoted).then_some((after, secret, written))
            });
            if let Some((after, secret, written)) = hit {
                out.push_str(written);
                (rest, before, found) = (after, secret.chars().next_back(), true);
            } else {
                out.push(c);
                rest = rest.get(c.len_utf8()..).unwrap_or_default();
                before = Some(c);
            }
        }
        if found {
            Cow::Owned(out)
        } else {
            Cow::Borrowed(text)
        }
    }

    /// [`Shown::text`] of an owned text.
    #[must_use]
    pub fn owned(&self, text: String) -> String {
        match self.text(&text) {
            Cow::Owned(shown) => shown,
            Cow::Borrowed(_) => text,
        }
    }

    /// Whether the block holds no secret.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }

    fn add(&mut self, secret: &str, written: &str) {
        if secret.trim().is_empty() {
            return;
        }
        // A message quotes a text with its quotes, newlines and backslashes escaped.
        let quoted = go_quote(secret);
        let quoted = quoted
            .strip_prefix('"')
            .and_then(|q| q.strip_suffix('"'))
            .unwrap_or_default();
        for text in [secret, quoted] {
            let new = text != written && !self.texts.iter().any(|(t, _)| t == text);
            if new && !text.is_empty() {
                self.texts.push((text.to_owned(), written.to_owned()));
            }
        }
        // Stable, so that of two spellings of one length the first noted is found first.
        self.texts.sort_by_key(|(t, _)| std::cmp::Reverse(t.len()));
    }

    /// Everything of `other`, too.
    pub(crate) fn extend(&mut self, other: &Shown) {
        for (secret, written) in &other.texts {
            self.add(secret, written);
        }
    }

    /// Every text of `v`, which doze.hcl reads as `reference` (`var.password`).
    pub(crate) fn add_value(&mut self, v: &Value, reference: &str) {
        for s in strings(v) {
            self.add(&s, &format!("${{{reference}}}"));
        }
    }

    /// A failed load's error, its secrets as doze.hcl writes them.
    pub(crate) fn error(&self, mut e: Error) -> Error {
        for d in &mut e.diags.0 {
            d.summary = self.owned(std::mem::take(&mut d.summary));
            d.detail = self.owned(std::mem::take(&mut d.detail));
        }
        e.text = self.owned(e.text);
        e.fix = e.fix.map(|f| self.owned(f));
        e
    }
}

impl<'a> Loader<'a, '_> {
    /// The secrets of a block's body, noted before the block is decoded, so that a refusal of it quotes none of them.
    /// `vm`: the block reads its references as the containers engine's VM reaches them.
    pub(crate) fn note_secrets(
        &mut self,
        body: &Body<'a>,
        stamp: Option<&BTreeMap<String, Value>>,
        vm: bool,
    ) -> Shown {
        let of = |ctx: &Context<'_>| of_block(&self.secrets, body, ctx);
        let shown = self.in_ctx(stamp, Probes::Outer, |ctx| {
            if vm {
                of(&ctx.child(crate::container_vm::seen_from_vm(ctx)))
            } else {
                of(ctx)
            }
        });
        self.shown.extend(&shown);
        shown
    }
}

/// The secrets of `body`, a block's, as `ctx` gives them their values: every argument that reads one, nested blocks'
/// too.
fn of_block(secrets: &Secrets, body: &Body<'_>, ctx: &Context<'_>) -> Shown {
    let mut out = Shown::default();
    for (syntax, src) in body.syntax_parts() {
        let mut n = Noting {
            secrets,
            src,
            ctx,
            out: &mut out,
        };
        n.body(syntax);
    }
    out
}

struct Noting<'x, 'c> {
    secrets: &'x Secrets,
    src: &'x Source,
    ctx: &'x Context<'c>,
    out: &'x mut Shown,
}

impl Noting<'_, '_> {
    fn body(&mut self, b: &Syntax) {
        for a in b.attributes() {
            if self.secrets.read_by(&a.value, self.src) {
                self.expr(&a.value);
            }
        }
        for inner in b.blocks() {
            self.body(&inner.body);
        }
    }

    fn eval(&self, e: &E) -> Option<Value> {
        let (v, ds) = Evaluator::new(self.src).eval(e, self.ctx);
        // As a block that reads something unanswered takes it.
        (!ds.has_errors()).then(|| settle(v, e, self.src, self.ctx, &Type::Dynamic))
    }

    fn expr(&mut self, e: &E) {
        if let Some(v) = self.eval(e) {
            self.value(&v, e);
        }
        // The secret itself, where a text has more than it.
        for t in variables(e, self.src) {
            if self.secrets.is_secret(&t)
                && let Some(v) = value_of(&t, self.ctx)
            {
                let (from, to) = (t.range.start.byte as usize, t.range.end.byte as usize);
                let written = self.src.text().get(from..to).unwrap_or("…");
                self.out.add_value(v, written);
            }
        }
    }

    /// The texts in `v`, each beside the part of `e` that wrote it.
    fn value(&mut self, v: &Value, e: &E) {
        if !self.secrets.read_by(e, self.src) {
            return;
        }
        match (v, e) {
            (_, E::Parenthesis(p)) => self.value(v, p.inner()),
            (Value::Tuple(vs), E::Array(a)) if a.len() == vs.len() => {
                for (v, e) in vs.iter().zip(a.iter()) {
                    self.value(v, e);
                }
            }
            (Value::Object(m), E::Object(o)) => {
                for (k, v) in m {
                    self.value(v, member(o, k).unwrap_or(e));
                }
            }
            _ => match probe_of(e, v) {
                Some((_, arg)) => {
                    if let Some(v) = self.eval(arg) {
                        self.value(&v, arg);
                    }
                }
                None => {
                    let written = written(e, self.src);
                    for s in strings(v) {
                        self.out.add(&s, &written);
                    }
                    if let Some(t) = template_of(e) {
                        self.interpolated(t);
                    }
                }
            },
        }
    }

    /// Each secret a template puts in, as it puts it in (`urlencode(var.password)` is not the variable's own text).
    fn interpolated(&mut self, t: &Template) {
        for part in t.iter() {
            let Element::Interpolation(i) = part else {
                continue;
            };
            if !self.secrets.read_by(&i.expr, self.src) {
                continue;
            }
            let written = format!("${{{}}}", text_of(&i.expr, self.src));
            for s in self.eval(&i.expr).iter().flat_map(strings) {
                self.out.add(&s, &written);
            }
        }
    }
}

/// An expression as doze.hcl writes it: a string without its quotes, anything else as it is.
fn written(e: &E, src: &Source) -> String {
    match (e, template_of(e)) {
        (E::String(s), _) => s.value().clone(),
        (_, Some(t)) => t
            .iter()
            .map(|part| match part {
                Element::Literal(l) => l.value().clone(),
                Element::Interpolation(i) => format!("${{{}}}", text_of(&i.expr, src)),
                Element::Directive(d) => text_of(d.as_ref(), src).to_owned(),
            })
            .collect(),
        _ => text_of(e, src).to_owned(),
    }
}

/// Every text in a value; a number's is how a string writes it.
fn strings(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![s.clone()],
        Value::Number(n) => vec![n.text()],
        Value::Tuple(vs) | Value::List(_, vs) | Value::Set(_, vs) => {
            vs.iter().flat_map(strings).collect()
        }
        Value::Object(m) | Value::Map(_, m) => m.values().flat_map(strings).collect(),
        Value::Null(_) | Value::Unknown(..) | Value::Bool(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::Shown;

    fn shown(pairs: &[(&str, &str)]) -> Shown {
        let mut s = Shown::default();
        for (secret, written) in pairs {
            s.add(secret, written);
        }
        s
    }

    #[test]
    fn a_text_is_shown_as_written_whole_or_inside_another() {
        let s = shown(&[
            ("hunter2", "${var.pw}"),
            ("cli -a hunter2 ping", "cli -a ${var.pw} ping"),
        ]);
        assert_eq!(s.text("cli -a hunter2 ping"), "cli -a ${var.pw} ping");
        assert_eq!(
            s.text("setup step \"cli -a hunter2 ping\" failed: hunter2?"),
            "setup step \"cli -a ${var.pw} ping\" failed: ${var.pw}?"
        );
        assert_eq!(s.text("nothing here"), "nothing here");
        assert!(!format!("{s:?}").contains("hunter2"));
    }

    #[test]
    fn what_is_put_in_is_not_looked_through() {
        let s = shown(&[("var.", "${local.a}"), ("hunter2", "${var.pw}")]);
        assert_eq!(s.text("x hunter2"), "x ${var.pw}");
    }

    #[test]
    fn a_short_secret_is_found_whole_or_in_quotes_only() {
        let s = shown(&[("ab", "${var.pin}")]);
        assert_eq!(s.text("ab"), "${var.pin}");
        assert_eq!(s.text("run = \"ab\": about"), "run = \"${var.pin}\": about");
    }

    #[test]
    fn a_quoted_text_is_found_with_its_escapes() {
        let s = shown(&[("say \"hi\"\n", "${var.cmd}")]);
        assert_eq!(
            s.text("step \"say \\\"hi\\\"\\n\" failed"),
            "step \"${var.cmd}\" failed"
        );
    }
}
