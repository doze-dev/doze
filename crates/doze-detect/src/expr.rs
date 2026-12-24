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

    /// Whether it reads another block.
    pub(crate) fn refers(&self) -> bool {
        let block = |c: &str| ["container.", "module."].iter().any(|k| c.contains(k));
        self.0
            .iter()
            .any(|p| matches!(p, Part::Code(c) if block(c)))
    }

    /// The value with its text and its expressions each written anew.
    fn each(&self, text: impl Fn(&str) -> String, code: impl Fn(&str) -> String) -> Expr {
        let mut out = Expr::default();
        for p in &self.0 {
            match p {
                Part::Text(t) => out.push_text(&text(t)),
                Part::Code(c) => out.push(Expr::code(code(c))),
            }
        }
        out
    }

    /// The value as one piece of a URL: its text escaped here, its expressions by `urlencode` when doze.hcl is read.
    pub(crate) fn url_encoded(&self) -> Expr {
        self.each(percent, |c| format!("urlencode({c})"))
    }

    /// The value as one word of a shell line, whatever is in it.
    pub(crate) fn shell_word(&self) -> Expr {
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c);
        if let Some(t) = self
            .literal()
            .filter(|t| !t.is_empty() && t.chars().all(plain))
        {
            return Expr::from(t);
        }
        let mut out = Expr::from("'");
        out.push(self.each(
            |t| t.replace('\'', "'\\''"),
            |c| format!("replace({c}, \"'\", \"'\\\\''\")"),
        ));
        out.push_text("'");
        out
    }

    /// Splits it into words as a shell does, without running one: spaces part words, quotes and a backslash hold them
    /// together, and an expression is part of the word it stands in. With each word, whether it is an expression alone
    /// and in no quotes, which a shell would split further. `None` when a quote is left open.
    pub(crate) fn words(&self) -> Option<Vec<(Expr, bool)>> {
        let mut out = Vec::new();
        let mut word: Option<Expr> = None;
        let mut quote: Option<char> = None;
        let mut quoted = false;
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
                        (quote, quoted) = (Some(c), true);
                        word.get_or_insert_default();
                    }
                    (None | Some('"'), '\\') => {
                        let next = chars.next().unwrap_or('\\');
                        word.get_or_insert_default().push_text(&next.to_string());
                    }
                    (None, c) if c.is_whitespace() => {
                        out.extend(word.take().map(|w| (w, quoted)));
                        quoted = false;
                    }
                    (_, c) => word.get_or_insert_default().push_text(&c.to_string()),
                }
            }
        }
        out.extend(word.map(|w| (w, quoted)));
        let open = |(w, quoted): (Expr, bool)| {
            let alone = !quoted && matches!(w.0.as_slice(), [Part::Code(_)]);
            (w, alone)
        };
        quote.is_none().then(|| out.into_iter().map(open).collect())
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
        let words = e.words().unwrap();
        let words: Vec<String> = words.iter().map(|(w, _)| w.hcl()).collect();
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
        let e = mixed(&[("a ", "X"), (" \"", "Y"), ("\" z", "Z")]);
        let alone: Vec<bool> = e.words().unwrap().iter().map(|(_, a)| *a).collect();
        assert_eq!(alone, [false, true, false, false]);
    }

    #[test]
    fn a_word_of_a_shell_line_holds_whatever_is_in_it() {
        assert_eq!(Expr::from("a-b").shell_word().hcl(), "\"a-b\"");
        assert_eq!(Expr::from("it's").shell_word().hcl(), "\"'it'\\\\''s'\"");
        assert_eq!(
            mixed(&[("", "env(\"A\")")]).shell_word().hcl(),
            "\"'${replace(env(\"A\"), \"'\", \"'\\\\''\")}'\""
        );
    }
}
