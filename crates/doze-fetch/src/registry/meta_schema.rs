//! A module's documentation (`meta.yaml`) read back as the schema its manifest declared, so a block can be checked
//! against it without running the module. What the documentation leaves out stays out: a block's own blocks and whether
//! a block may repeat. Blocks are therefore returned as repeatable, and with no blocks inside.

use super::meta::{Arg, Meta};
use doze_module_proto::msg::hello::{Attr, BlockSchema, Schema, Type};

impl Meta {
    /// The arguments and blocks the documentation lists.
    pub fn schema(&self) -> Schema {
        Schema {
            attrs: self.arguments.iter().map(attr).collect(),
            blocks: self
                .blocks
                .iter()
                .map(|b| BlockSchema {
                    name: b.name.clone(),
                    labels: (!b.label.is_empty())
                        .then(|| b.label.clone())
                        .into_iter()
                        .collect(),
                    repeated: true,
                    doc: b.desc.clone(),
                    schema: Schema {
                        attrs: b.arguments.iter().map(attr).collect(),
                        blocks: Vec::new(),
                    },
                })
                .collect(),
        }
    }
}

fn attr(a: &Arg) -> Attr {
    Attr {
        name: a.name.clone(),
        ty: parse_type(&a.ty),
        required: a.required,
        default: None,
        doc: a.desc.clone(),
        since: None,
        until: None,
    }
}

/// `string`, `number`, `bool`, `list(T)`, `map(T)`; anything else is `any` (nothing is claimed about it).
fn parse_type(t: &str) -> Type {
    let inner = |open: &str| t.strip_prefix(open)?.strip_suffix(')');
    match t.trim() {
        "string" => Type::String,
        "number" => Type::Number,
        "bool" => Type::Bool,
        _ => match (inner("list("), inner("map(")) {
            (Some(i), _) => Type::List(Box::new(parse_type(i))),
            (_, Some(i)) => Type::Map(Box::new(parse_type(i))),
            _ => Type::Any,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_documentation_reads_back_as_a_schema() {
        let m = super::super::meta::parse(
            "title: x\nconfig:\n  arguments:\n    - name: a\n      type: list(map(string))\n      required: true\n    - name: b\n      type: weird\n  blocks:\n    - name: role\n      label: name\n      arguments:\n        - name: login\n          type: bool\n",
        )
        .unwrap();
        let s = m.schema();
        assert_eq!(
            s.attrs[0].ty,
            Type::List(Box::new(Type::Map(Box::new(Type::String))))
        );
        assert!(s.attrs[0].required);
        assert_eq!(s.attrs[1].ty, Type::Any);
        assert_eq!(s.blocks[0].labels, ["name"]);
        assert_eq!(s.blocks[0].schema.attrs[0].ty, Type::Bool);
    }
}
