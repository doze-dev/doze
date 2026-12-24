//! A YAML text as a tree, for the Compose reader: built from the parser's events one at a time, so neither a deep file
//! nor a file of aliases costs more than its own size. An alias shares what its anchor holds (it is never copied out),
//! and nothing below [`DEEPEST`] is kept: a Compose file's own words are far above it.

use std::collections::BTreeMap;
use std::rc::Rc;
use yaml_rust2::parser::{Event, Parser};
use yaml_rust2::scanner::TScalarStyle;

/// How many maps and lists may hold one another; what is below is read as nothing.
const DEEPEST: usize = 32;

/// How many merge keys (`<<`) are followed to find one entry.
const MERGES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Node {
    /// Nothing written, `null` or `~`.
    Null,
    Text(String),
    Map(Vec<(String, Rc<Node>)>),
    List(Vec<Rc<Node>>),
}

impl Node {
    /// The entry `key` of a map, its own before one merged in with `<<`.
    pub(crate) fn get(&self, key: &str) -> Option<&Node> {
        let mut left = MERGES;
        self.find(key, &mut left)
    }

    fn find(&self, key: &str, left: &mut usize) -> Option<&Node> {
        let Node::Map(entries) = self else {
            return None;
        };
        if let Some((_, v)) = entries.iter().find(|(k, _)| k == key) {
            return Some(v);
        }
        for (_, merged) in entries.iter().filter(|(k, _)| k == "<<") {
            for from in merged.items() {
                *left = left.checked_sub(1)?;
                if let Some(v) = from.find(key, left) {
                    return Some(v);
                }
            }
        }
        None
    }

    /// A map's entries in the file's order, with what `<<` merges in after its own.
    pub(crate) fn entries(&self) -> Vec<(&str, &Node)> {
        let mut out: Vec<(&str, &Node)> = Vec::new();
        let mut left = MERGES;
        self.gather(&mut out, &mut left);
        out
    }

    fn gather<'n>(&'n self, out: &mut Vec<(&'n str, &'n Node)>, left: &mut usize) {
        let Node::Map(entries) = self else {
            return;
        };
        for (k, v) in entries.iter().filter(|(k, _)| k != "<<") {
            if !out.iter().any(|(seen, _)| seen == k) {
                out.push((k, v));
            }
        }
        for (_, merged) in entries.iter().filter(|(k, _)| k == "<<") {
            for from in merged.items() {
                let Some(fewer) = left.checked_sub(1) else {
                    return;
                };
                *left = fewer;
                from.gather(out, left);
            }
        }
    }

    /// A list's items; anything else but nothing is a list of itself, as Compose reads `env_file: .env`.
    pub(crate) fn items(&self) -> Vec<&Node> {
        match self {
            Node::Null => Vec::new(),
            Node::List(l) => l.iter().map(Rc::as_ref).collect(),
            one => vec![one],
        }
    }

    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Node::Text(t) => Some(t),
            _ => None,
        }
    }

    pub(crate) fn is_true(&self) -> bool {
        self.text() == Some("true")
    }
}

/// A map or a list being read, with the anchor it was given.
enum Open {
    Map {
        entries: Vec<(String, Rc<Node>)>,
        key: Option<String>,
        anchor: usize,
    },
    List {
        items: Vec<Rc<Node>>,
        anchor: usize,
    },
}

#[derive(Default)]
struct Builder {
    open: Vec<Open>,
    anchors: BTreeMap<usize, Rc<Node>>,
    /// How many maps and lists are open below [`DEEPEST`], which are not kept.
    ignored: usize,
    root: Option<Rc<Node>>,
}

impl Builder {
    fn value(&mut self, node: Rc<Node>, anchor: usize) {
        if self.ignored > 0 {
            return;
        }
        if anchor > 0 {
            self.anchors.insert(anchor, Rc::clone(&node));
        }
        match self.open.last_mut() {
            None => self.root = Some(node),
            Some(Open::List { items, .. }) => items.push(node),
            Some(Open::Map { entries, key, .. }) => match key.take() {
                Some(k) => entries.push((k, node)),
                // A key that is not text (`? [a, b]`) is one no Compose file means.
                None => *key = Some(node.text().unwrap_or_default().to_owned()),
            },
        }
    }

    fn begin(&mut self, open: Open) {
        if self.ignored > 0 || self.open.len() >= DEEPEST {
            self.ignored += 1;
        } else {
            self.open.push(open);
        }
    }

    fn end(&mut self) {
        if self.ignored > 0 {
            self.ignored -= 1;
            if self.ignored == 0 {
                self.value(Rc::new(Node::Null), 0);
            }
            return;
        }
        match self.open.pop() {
            Some(Open::Map {
                entries, anchor, ..
            }) => self.value(Rc::new(Node::Map(entries)), anchor),
            Some(Open::List { items, anchor }) => self.value(Rc::new(Node::List(items)), anchor),
            None => {}
        }
    }
}

/// The first document of `text`; `None` when it is not YAML.
pub(crate) fn read(text: &str) -> Option<Rc<Node>> {
    let mut parser = Parser::new_from_str(text);
    let mut b = Builder::default();
    loop {
        match parser.next_token().ok()?.0 {
            Event::Scalar(t, style, anchor, _) => {
                let null = style == TScalarStyle::Plain && matches!(t.as_str(), "" | "~" | "null");
                let node = if null { Node::Null } else { Node::Text(t) };
                b.value(Rc::new(node), anchor);
            }
            Event::Alias(anchor) => {
                let node = b.anchors.get(&anchor).cloned();
                b.value(node.unwrap_or_else(|| Rc::new(Node::Null)), 0);
            }
            Event::MappingStart(anchor, _) => b.begin(Open::Map {
                entries: Vec::new(),
                key: None,
                anchor,
            }),
            Event::SequenceStart(anchor, _) => b.begin(Open::List {
                items: Vec::new(),
                anchor,
            }),
            Event::MappingEnd | Event::SequenceEnd => b.end(),
            Event::DocumentEnd | Event::StreamEnd => break,
            _ => {}
        }
    }
    Some(b.root.unwrap_or_else(|| Rc::new(Node::Null)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn an_alias_and_a_merge_read_as_what_they_name() {
        let t = "x-env: &env\n  A: one\n  B: two\ns:\n  <<: *env\n  B: three\nt: *env\n";
        let n = read(t).unwrap();
        let s = n.get("s").unwrap();
        assert_eq!(s.get("A").and_then(Node::text), Some("one"));
        assert_eq!(s.get("B").and_then(Node::text), Some("three"));
        let keys: Vec<&str> = s.entries().into_iter().map(|(k, _)| k).collect();
        assert_eq!(keys, ["B", "A"]);
        assert_eq!(
            n.get("t").and_then(|t| t.get("B")).and_then(Node::text),
            Some("two")
        );
    }

    #[test]
    fn a_file_of_aliases_and_a_deep_one_cost_their_own_size() {
        let mut t = String::from("a0: &a0 [x, x]\n");
        for i in 1..60 {
            let p = i - 1;
            t.push_str(&format!("a{i}: &a{i} [*a{p}, *a{p}, *a{p}, *a{p}]\n"));
        }
        t.push_str("s: {<<: [*a59, *a59]}\n");
        let n = read(&t).unwrap();
        assert_eq!(n.get("a59").unwrap().items().len(), 4);
        assert_eq!(n.get("s").unwrap().get("nothing"), None);
        let deep = "- ".repeat(5_000);
        assert!(matches!(*read(&deep).unwrap(), Node::List(_)));
    }

    #[test]
    fn a_quoted_null_is_text() {
        let n = read("a: null\nb: 'null'\nc:\nd: \"\"\n").unwrap();
        assert_eq!(n.get("a"), Some(&Node::Null));
        assert_eq!(n.get("b").and_then(Node::text), Some("null"));
        assert_eq!(n.get("c"), Some(&Node::Null));
        assert_eq!(n.get("d").and_then(Node::text), Some(""));
    }
}
