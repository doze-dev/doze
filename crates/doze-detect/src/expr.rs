//! A value of doze.hcl made of text and of expressions (`env("DB_PASSWORD")`, `container.db.address`), and how it is
//! written: text as a string, one expression bare, and both together as a template.

use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Code(String),
}

/// Text and expressions, in order; two texts are never beside one another.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Expr(Vec<Part>);

impl From<&str> for Expr {
    fn from(text: &str) -> Expr {
        let mut e = Expr::default();
        e.push_text(text);
        e
    }
}

impl Expr {
    pub(crate) fn code(code: String) -> Expr {
        Expr(vec![Part::Code(code)])
    }

    pub(crate) fn push_text(&mut self, text: &str) {
        match self.0.last_mut() {
            _ if text.is_empty() => {}
            Some(Part::Text(t)) => t.push_str(text),
            _ => self.0.push(Part::Text(text.to_owned())),
        }
    }

    pub(crate) fn push(&mut self, other: Expr) {
        for p in other.0 {
            match p {
                Part::Text(t) => self.push_text(&t),
                code @ Part::Code(_) => self.0.push(code),
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The text, when there is no expression in it.
    pub(crate) fn literal(&self) -> Option<&str> {
        match self.0.as_slice() {
            [] => Some(""),
            [Part::Text(t)] => Some(t),
            _ => None,
        }
    }

    /// Whether `word` stands in its text.
    pub(crate) fn mentions(&self, word: &str) -> bool {
        let has = |p: &Part| matches!(p, Part::Text(t) if t.contains(word));
        self.0.iter().any(has)
    }

    /// The value as one piece of a URL: its text escaped here, its expressions by `urlencode` when doze.hcl is read.
    pub(crate) fn url_encoded(&self) -> Expr {
        let mut out = Expr::default();
        for p in &self.0 {
            match p {
                Part::Text(t) => out.push_text(&percent(t)),
                Part::Code(c) => out.push(Expr::code(format!("urlencode({c})"))),
            }
        }
        out
    }

    /// Splits it into words as a shell does, without running one: spaces part words, quotes and a backslash hold them
    /// together, and an expression is part of the word it stands in. `None` when a quote is left open.
    pub(crate) fn words(&self) -> Option<Vec<Expr>> {
        let mut out = Vec::new();
        let mut word: Option<Expr> = None;
        let mut quote: Option<char> = None;
        for p in &self.0 {
            let text = match p {
                Part::Code(c) => {
                    word.get_or_insert_default().push(Expr::code(c.clone()));
                    continue;
                }
                Part::Text(t) => t,
            };
            let mut chars = text.chars();
            while let Some(c) = chars.next() {
                match (quote, c) {
                    (Some(q), c) if c == q => quote = None,
                    (None, '"' | '\'') => {
                        quote = Some(c);
                        word.get_or_insert_default();
                    }
                    (None | Some('"'), '\\') => {
                        let next = chars.next().unwrap_or('\\');
                        word.get_or_insert_default().push_text(&next.to_string());
                    }
                    (None, c) if c.is_whitespace() => out.extend(word.take()),
                    (_, c) => word.get_or_insert_default().push_text(&c.to_string()),
                }
            }
        }
        out.extend(word);
        quote.is_none().then_some(out)
    }

    /// As doze.hcl writes it.
    pub(crate) fn hcl(&self) -> String {
        if let [Part::Code(c)] = self.0.as_slice() {
            return c.clone();
        }
        let mut out = String::from("\"");
        for (i, p) in self.0.iter().enumerate() {
            match p {
                Part::Code(c) => {
                    let _ = write!(out, "${{{c}}}");
                }
                Part::Text(t) => {
                    out.push_str(&crate::render::escape(t));
                    // `$` before `${` would read as a doubled one, which is text.
                    if i + 1 < self.0.len()
                        && let Some(last @ ('$' | '%')) = t.chars().last()
                    {
                        out.pop();
                        let _ = write!(out, "${{\"{last}\"}}");
                    }
                }
            }
        }
        out.push('"');
        out
    }
}

/// `text` with everything but the unreserved characters of a URL escaped.
fn percent(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn mixed(parts: &[(&str, &str)]) -> Expr {
        let mut e = Expr::default();
        for (text, code) in parts {
            e.push_text(text);
            if !code.is_empty() {
                e.push(Expr::code((*code).to_owned()));
            }
        }
        e
    }

    #[test]
    fn text_is_a_string_and_an_expression_is_bare() {
        assert_eq!(Expr::from("a \"b\"").hcl(), "\"a \\\"b\\\"\"");
        assert_eq!(Expr::from("\"b").hcl(), "\"\\\"b\"");
        assert_eq!(Expr::default().hcl(), "\"\"");
        assert_eq!(mixed(&[("", "env(\"A\")")]).hcl(), "env(\"A\")");
        assert_eq!(
            mixed(&[("x-", "env(\"A\")"), ("-y", "")]).hcl(),
            "\"x-${env(\"A\")}-y\""
        );
        assert_eq!(
            mixed(&[("${no}$", "a.b")]).hcl(),
            "\"$${no}${\"$\"}${a.b}\""
        );
    }

    #[test]
    fn a_piece_of_a_url_is_escaped() {
        let e = mixed(&[("p@ss/$", "env(\"A\")")]);
        assert_eq!(
            e.url_encoded().hcl(),
            "\"p%40ss%2F%24${urlencode(env(\"A\"))}\""
        );
    }

    #[test]
    fn words_are_a_shell_s() {
        let e = mixed(&[
            ("redis-server --requirepass '", "env(\"P W\")"),
            (" x' a\\ b \"\" ", ""),
        ]);
        let words: Vec<String> = e.words().unwrap().iter().map(Expr::hcl).collect();
        assert_eq!(
            words,
            [
                "\"redis-server\"",
                "\"--requirepass\"",
                "\"${env(\"P W\")} x\"",
                "\"a b\"",
                "\"\""
            ]
        );
        assert_eq!(Expr::from("a 'b").words(), None);
    }
}
