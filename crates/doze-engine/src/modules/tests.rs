//! What the structure's fingerprint leaves out.

use super::*;
use doze_module_proto::msg::value::Span;

fn at(start: u32, value: Value) -> Node {
    Node {
        span: Span {
            file: 0,
            start,
            end: start + 1,
        },
        value,
    }
}

#[test]
fn where_a_value_was_written_is_not_part_of_the_structure() {
    let block = |shift: u32, db: &str| {
        let inner = at(shift + 2, Value::String(db.into()));
        let list = at(shift + 1, Value::List(vec![inner]));
        at(shift, Value::Map([("databases".to_string(), list)].into()))
    };
    assert_eq!(
        without_spans(&block(10, "shop")),
        without_spans(&block(90, "shop"))
    );
    assert_ne!(
        without_spans(&block(10, "shop")),
        without_spans(&block(10, "orders"))
    );
    assert_eq!(
        without_spans(&block(10, "shop")),
        Node::bare(Value::Map(
            [(
                "databases".to_string(),
                Node::bare(Value::List(vec![Node::bare(Value::String("shop".into()))]))
            )]
            .into()
        ))
    );
}
