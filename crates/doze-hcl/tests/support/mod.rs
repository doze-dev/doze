//! What the oracle tests share: Go's evaluation context and value encoding (tools/oracle-dump).
#![allow(dead_code)]

use doze_hcl::{Number, Type, Value};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;

fn n(s: &str) -> Value {
    Value::Number(Number::parse(s).unwrap())
}

fn obj(pairs: &[(&str, Value)]) -> Value {
    Value::Object(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    )
}

/// The oracle's context (tools/oracle-dump/eval.go `testContext`).
pub(crate) fn variables() -> BTreeMap<String, Value> {
    let s = Value::string;
    let tags = Value::list(Type::String, vec![s("a"), s("b"), s("c")]).unwrap();
    let env = Value::map(
        Type::String,
        [("A", s("1")), ("B", s("2"))]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
    )
    .unwrap();
    let set = Value::set(Type::String, vec![s("b"), s("a")]).unwrap();
    let users = Value::Tuple(vec![
        obj(&[("name", s("ann")), ("age", n("31"))]),
        obj(&[("name", s("bo")), ("age", n("27"))]),
    ]);
    let var = obj(&[
        ("name", s("shop")),
        ("port", n("8080")),
        ("tags", tags),
        ("env", env),
        ("flag", Value::Bool(true)),
        ("none", Value::Null(Type::String)),
        ("set", set),
        ("users", users),
        ("later", Value::unknown(Type::String)),
        ("any", Value::DYNAMIC),
    ]);
    let local = obj(&[("base", s("/srv")), ("n", n("3"))]);
    [("var".to_owned(), var), ("local".to_owned(), local)]
        .into_iter()
        .collect()
}

pub(crate) fn canon(v: &Value) -> Json {
    match v {
        Value::Unknown(..) => json!({"unknown": true}),
        Value::Null(_) => Json::Null,
        Value::String(s) => json!(s),
        Value::Bool(b) => json!(b),
        Value::Number(n) => json!({"num": n.text()}),
        Value::List(_, es) | Value::Set(_, es) | Value::Tuple(es) => {
            Json::Array(es.iter().map(canon).collect())
        }
        Value::Map(_, m) | Value::Object(m) => {
            json!({"obj": m.iter().map(|(k, v)| json!([k, canon(v)])).collect::<Vec<_>>()})
        }
    }
}

/// Go's answers with each place said our way: `x.hcl:1,6-16` and `x.hcl:1,6-2,3` are `x.hcl:1:6` here, the form an
/// error's own place has and an editor opens (difference 20 in doze-config's `differences.rs`).
pub(crate) fn our_places(text: &str) -> String {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let mut parts = text.split(".hcl:");
    let mut out = parts.next().unwrap_or("").to_owned();
    for p in parts {
        out.push_str(".hcl:");
        let line = digits(p);
        let rest = p.get(line..).unwrap_or("");
        let column = rest.strip_prefix(',').map_or(0, digits);
        let to = rest.get(1 + column..).and_then(|r| r.strip_prefix('-'));
        let Some(to) = to.filter(|_| line > 0 && column > 0) else {
            out.push_str(p);
            continue;
        };
        let mut left = to.get(digits(to)..).unwrap_or("");
        if let Some(l) = left.strip_prefix(',').filter(|l| digits(l) > 0) {
            left = l.get(digits(l)..).unwrap_or("");
        }
        out.push_str(&format!("{}:{}{left}", &p[..line], &rest[1..=column]));
    }
    out
}
