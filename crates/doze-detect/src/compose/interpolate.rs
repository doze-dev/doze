//! Compose's variables in a value (`${DB_PASSWORD:-app}`, `$TAG`, `$$`), read as doze.hcl reads one: `env("…")`, never
//! the value itself, which may be a password. A port, an image's tag and a path are read through to their value.

use crate::expr::Expr;
use std::collections::{BTreeMap, BTreeSet};

/// How many defaults may stand in one another.
const NESTED: usize = 8;
/// The longest value of `.env` that is read through to the variables in it.
const LONGEST: usize = 4096;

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

/// A line of arguments, as [`Value::spelled_out`] leaves it.
pub(crate) struct Line {
    pub(crate) value: Value,
    /// The variables whose defaults were written out.
    pub(crate) written: Vec<String>,
    /// The variables that may hold several words, for all that is known here.
    pub(crate) unsure: Vec<String>,
}

/// What `.env` sets, a value made of others (`TAG=${BASE}-alpine`) with them in it. One that needs a variable the
/// file does not set is left out, as nothing here knows it.
pub(crate) fn settled(raw: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let (mut done, mut open) = (BTreeMap::new(), Vec::new());
    for (name, value) in raw {
        if !value.contains('$') {
            done.insert(name.clone(), value.clone());
        } else if value.len() <= LONGEST {
            open.push((name, Value::read(value)));
        }
    }
    for _ in 0..NESTED {
        let before = open.len();
        open.retain(|(name, value)| {
            let waits = value
                .names()
                .iter()
                .any(|n| raw.contains_key(n) && !done.contains_key(n));
            let found = value
                .resolve(&done)
                .filter(|v| !waits && v.len() <= LONGEST);
            let left = found.is_none();
            done.extend(found.map(|v| ((*name).clone(), v)));
            left
        });
        if open.len() == before {
            break;
        }
    }
    done
}

impl Value {
    /// The variables in it, those of its defaults too.
    fn names(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        self.expr(&mut |t, _| Expr::from(t), &mut |name, _| {
            out.insert(name.to_owned());
        });
        out
    }

    /// Whether it is nothing when its variables are not set.
    pub(crate) fn may_be_empty(&self) -> bool {
        self.0.iter().all(|p| match p {
            Piece::Text(t) => t.trim().is_empty(),
            Piece::Or(_, word) => Value(word.clone()).may_be_empty(),
            Piece::Var(_) | Piece::Then(..) => true,
        })
    }

    /// Whether it is one variable and nothing else.
    pub(crate) fn is_variable(&self) -> bool {
        matches!(self.0.as_slice(), [Piece::Var(_) | Piece::Or(..)])
    }

    /// A line of arguments with each default that is several words in place of its variable, as Compose splits a line
    /// after it has filled it in.
    pub(crate) fn spelled_out(&self, dotenv: &BTreeMap<String, String>) -> Line {
        let several = |t: &str| t.trim().contains(char::is_whitespace);
        let mut line = Line {
            value: Value(Vec::new()),
            written: Vec::new(),
            unsure: Vec::new(),
        };
        for p in &self.0 {
            match p {
                Piece::Or(name, word)
                    if !dotenv.contains_key(name)
                        && word
                            .iter()
                            .any(|w| matches!(w, Piece::Text(t) if several(t))) =>
                {
                    line.written.push(name.clone());
                    line.value.0.extend(word.iter().cloned());
                    continue;
                }
                Piece::Var(name) if dotenv.get(name).is_none_or(|v| several(v)) => {
                    line.unsure.push(name.clone());
                }
                Piece::Or(name, _) if dotenv.get(name).is_some_and(|v| several(v)) => {
                    line.unsure.push(name.clone());
                }
                _ => {}
            }
            line.value.0.push(p.clone());
        }
        line
    }

    /// The value as the source of a mount: this folder for `$PWD`, and for a variable nothing here sets a default that
    /// says so, as doze.hcl takes no empty source. Also those variables.
    pub(crate) fn as_source(&self, dotenv: &BTreeMap<String, String>) -> (Value, Vec<String>) {
        let mut unset = Vec::new();
        let mut out = Vec::new();
        for (i, p) in self.0.iter().enumerate() {
            let (name, word) = match p {
                Piece::Var(name) => (name, None),
                Piece::Or(name, word) => (name, Some(Value(word.clone()))),
                // Alone, it is an empty source when the variable is not set.
                Piece::Then(name, _) if self.0.len() == 1 => (name, None),
                other => {
                    out.push(other.clone());
                    continue;
                }
            };
            let empty = word
                .as_ref()
                .is_none_or(|w| w.resolve(dotenv).is_some_and(|v| v.is_empty()));
            out.push(match word {
                _ if name == "PWD" => Piece::Text(".".into()),
                None if name == "HOME" => p.clone(),
                Some(word) if !empty => {
                    let (word, more) = word.as_source(dotenv);
                    unset.extend(more);
                    Piece::Or(name.clone(), word.0)
                }
                _ => {
                    unset.push(name.clone());
                    let here = if i == 0 { "./" } else { "" };
                    let word = Piece::Text(format!("{here}{}", doze_config::unset::stand_in(name)));
                    Piece::Or(name.clone(), vec![word])
                }
            });
        }
        (Value(out), unset)
    }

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
    fn dotenv_s_values_are_read_through() {
        let raw = [
            ("BASE", "16"),
            ("TAG", "${BASE}-alpine"),
            ("A", "${B:-x}"),
            ("B", "$TAG"),
            ("LOOP", "$LOOP"),
            ("SHELL_ONLY", "$NOT_HERE/x"),
        ];
        let raw = raw.map(|(k, v)| (k.to_owned(), v.to_owned()));
        let got = settled(&BTreeMap::from(raw));
        let want = [
            ("A", "16-alpine"),
            ("B", "16-alpine"),
            ("BASE", "16"),
            ("TAG", "16-alpine"),
        ];
        let want = want.map(|(k, v)| (k.to_owned(), v.to_owned()));
        assert_eq!(got, BTreeMap::from(want));
    }

    /// Each value names the one before it many times over: it stops growing.
    #[test]
    fn dotenv_s_values_do_not_grow_without_end() {
        let mut raw = BTreeMap::from([("V0".to_owned(), "x".repeat(100))]);
        for i in 1..20 {
            raw.insert(format!("V{i}"), format!("${{V{}}}", i - 1).repeat(100));
        }
        assert!(settled(&raw).values().all(|v| v.len() <= LONGEST));
    }

    #[test]
    fn a_mount_s_source_is_never_empty() {
        let env = BTreeMap::from([("SET", "/a"), ("EMPTY", "")].map(|(k, v)| (k.into(), v.into())));
        let source = |t: &str| {
            let (v, unset) = Value::read(t).defaulted(&env).as_source(&env);
            let text = v.expr(&mut |t, _| Expr::from(t), &mut |_, _| {}).hcl();
            (text, unset.len())
        };
        for (text, want, unset) in [
            ("${PWD}/x", "\"./x\"", 0),
            ("$HOME", "env(\"HOME\")", 0),
            ("$SET/x", "\"${env(\"SET\", \"/a\")}/x\"", 0),
            ("$D", "env(\"D\", \"./D-is-not-set\")", 1),
            ("/a/${D}", "\"/a/${env(\"D\", \"D-is-not-set\")}\"", 1),
            ("${D:-}", "env(\"D\", \"./D-is-not-set\")", 1),
            ("$EMPTY", "env(\"EMPTY\", \"./EMPTY-is-not-set\")", 1),
            ("${D:-$HOME/d}", "env(\"D\", \"${env(\"HOME\")}/d\")", 0),
            ("${D:-./d}", "env(\"D\", \"./d\")", 0),
        ] {
            assert_eq!(source(text), (want.to_owned(), unset), "{text}");
        }
    }

    #[test]
    fn defaults_in_defaults_end() {
        let deep = "${A:-".repeat(5_000) + &"}".repeat(5_000);
        assert!(hcl(&deep).starts_with("env(\"A\""));
    }
}
