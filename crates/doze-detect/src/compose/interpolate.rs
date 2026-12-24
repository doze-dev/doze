//! Compose's variables in a value (`${DB_PASSWORD:-app}`, `$TAG`, `$$`), read as doze.hcl reads one: `env("…")`, never
//! the value itself, which may be a password. A port, an image's tag and a path are read through to their value.

use crate::expr::Expr;
use std::collections::BTreeMap;

/// How many defaults may stand in one another.
const NESTED: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Text(String),
    /// `$NAME` or `${NAME}`.
    Var(String),
    /// `${NAME:-word}`, `${NAME-word}`.
    Or(String, Vec<Piece>),
    /// `${NAME:+word}`, `${NAME+word}`.
    Then(String, Vec<Piece>),
}

/// A value with its variables found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Value(Vec<Piece>);

/// The length of the variable's name at the start of `s`; 0 for none.
fn name_len(s: &str) -> usize {
    let first = s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    let end = s.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
    if first { end.unwrap_or(s.len()) } else { 0 }
}

/// What stands between the braces at the start of `s` (after `${`), and what follows them.
fn braced(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    let mut before = ' ';
    for (i, c) in s.char_indices() {
        match c {
            '{' if before == '$' => depth += 1,
            '}' if depth == 0 => return Some((s.get(..i)?, s.get(i + 1..)?)),
            '}' => depth -= 1,
            _ => {}
        }
        before = c;
    }
    None
}

fn pieces(text: &str, nested: usize) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('$') {
        plain.push_str(before);
        rest = after;
        let n = name_len(after);
        let found = if let Some(tail) = after.strip_prefix('$') {
            plain.push('$');
            rest = tail;
            None
        } else if n > 0 {
            let (name, tail) = after.split_at(n);
            rest = tail;
            Some(Piece::Var(name.to_owned()))
        } else if let Some((inside, tail)) = after.strip_prefix('{').and_then(braced)
            && let Some(piece) = variable(inside, nested)
        {
            rest = tail;
            Some(piece)
        } else {
            plain.push('$');
            None
        };
        if let Some(piece) = found {
            if !plain.is_empty() {
                out.push(Piece::Text(std::mem::take(&mut plain)));
            }
            out.push(piece);
        }
    }
    plain.push_str(rest);
    if !plain.is_empty() {
        out.push(Piece::Text(plain));
    }
    out
}

/// What `${…}` holds; `None` when it is not a variable Compose reads.
fn variable(inside: &str, nested: usize) -> Option<Piece> {
    let (name, rest) = inside.split_at(name_len(inside));
    let op = rest.trim_start_matches(':');
    if name.is_empty() || nested >= NESTED {
        return None;
    }
    let name = name.to_owned();
    match op.chars().next() {
        None => Some(Piece::Var(name)),
        // `:?` refuses an unset one with a message; doze.hcl has no such word.
        Some('?') => Some(Piece::Var(name)),
        Some('-') => Some(Piece::Or(name, pieces(op.get(1..)?, nested + 1))),
        Some('+') => Some(Piece::Then(name, pieces(op.get(1..)?, nested + 1))),
        Some(_) => None,
    }
}

impl Value {
    pub(crate) fn read(text: &str) -> Value {
        Value(pieces(text, 0))
    }

    /// The value Compose would use, from `.env` and the defaults. `None` when a variable has neither.
    pub(crate) fn resolve(&self, dotenv: &BTreeMap<String, String>) -> Option<String> {
        let mut out = String::new();
        for p in &self.0 {
            let of = |name: &str| dotenv.get(name).filter(|v| !v.is_empty());
            match p {
                Piece::Text(t) => out.push_str(t),
                Piece::Var(name) => out.push_str(dotenv.get(name)?),
                Piece::Or(name, word) => match of(name) {
                    Some(v) => out.push_str(v),
                    None => out.push_str(&Value(word.clone()).resolve(dotenv)?),
                },
                Piece::Then(name, word) => {
                    if of(name).is_some() {
                        out.push_str(&Value(word.clone()).resolve(dotenv)?);
                    }
                }
            }
        }
        Some(out)
    }

    /// The value with what `.env` says as its variables' default: for an image's tag or a path, never for a value
    /// that may be a secret.
    pub(crate) fn defaulted(&self, dotenv: &BTreeMap<String, String>) -> Value {
        let one = |p: &Piece| match p {
            Piece::Var(name) | Piece::Or(name, _) if dotenv.contains_key(name) => {
                let value = dotenv.get(name).cloned().unwrap_or_default();
                Piece::Or(name.clone(), vec![Piece::Text(value)])
            }
            other => other.clone(),
        };
        Value(self.0.iter().map(one).collect())
    }

    /// The value for doze.hcl. `text` writes each run of plain text (true when it starts the value, or a default
    /// that is the whole of it); `seen` hears each variable read, and whether it has a default.
    pub(crate) fn expr(
        &self,
        text: &mut dyn FnMut(&str, Place) -> Expr,
        seen: &mut dyn FnMut(&str, bool),
    ) -> Expr {
        let mut out = Expr::default();
        for (i, p) in self.0.iter().enumerate() {
            let quoted = |name: &str| crate::render::quote(name);
            match p {
                Piece::Text(t) => out.push(text(
                    t,
                    Place {
                        first: i == 0,
                        last: i + 1 == self.0.len(),
                    },
                )),
                Piece::Var(name) => {
                    seen(name, false);
                    out.push(Expr::code(format!("env({})", quoted(name))));
                }
                Piece::Or(name, word) => {
                    seen(name, true);
                    let word = Value(word.clone()).expr(text, seen).hcl();
                    out.push(Expr::code(format!("env({}, {word})", quoted(name))));
                }
                Piece::Then(name, word) => {
                    seen(name, true);
                    let word = Value(word.clone()).expr(text, seen).hcl();
                    let test = format!("(env({}) != \"\" ? {word} : \"\")", quoted(name));
                    out.push(Expr::code(test));
                }
            }
        }
        out
    }
}

/// Where a run of text stands in its value.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Place {
    pub(crate) first: bool,
    pub(crate) last: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hcl(text: &str) -> String {
        Value::read(text)
            .expr(&mut |t, _| Expr::from(t), &mut |_, _| {})
            .hcl()
    }

    #[test]
    fn a_variable_is_read_from_the_environment() {
        for (text, want) in [
            ("plain", "\"plain\""),
            ("$A", "env(\"A\")"),
            ("${A}", "env(\"A\")"),
            ("${A:-b}", "env(\"A\", \"b\")"),
            ("${A-}", "env(\"A\", \"\")"),
            ("${A:?set it}", "env(\"A\")"),
            ("${A:-${B:-c}}/d", "\"${env(\"A\", env(\"B\", \"c\"))}/d\""),
            ("${A:+on}", "(env(\"A\") != \"\" ? \"on\" : \"\")"),
            ("a$$b $", "\"a$b $\""),
            ("$${A}", "\"$${A}\""),
            ("${A B}", "\"$${A B}\""),
            ("${A", "\"$${A\""),
        ] {
            assert_eq!(hcl(text), want, "{text}");
        }
    }

    #[test]
    fn a_value_is_found_in_dotenv_and_the_defaults() {
        let env = BTreeMap::from([("A".to_owned(), "1".to_owned())]);
        let get = |t: &str| Value::read(t).resolve(&env);
        assert_eq!(get("x${A}y${B:-2}").as_deref(), Some("x1y2"));
        assert_eq!(get("${A:+z}").as_deref(), Some("z"));
        assert_eq!(get("${B}"), None);
    }

    #[test]
    fn defaults_in_defaults_end() {
        let deep = "${A:-".repeat(5_000) + &"}".repeat(5_000);
        assert!(hcl(&deep).starts_with("env(\"A\""));
    }
}
