#![allow(clippy::unwrap_used)]
use super::*;

/// Every field asked for.
fn full() -> ContainerRequest {
    serde_json::from_slice(include_bytes!("asked_request.json")).unwrap()
}

#[test]
fn the_format_is_this_one_field_for_field() {
    let want: Value = serde_json::from_slice(include_bytes!("asked_document.json")).unwrap();
    assert_eq!(doc(&full()), want);
}

/// A field of the request that nobody has said the name of here would be missing without a word.
#[test]
fn no_field_of_the_request_is_forgotten() {
    let of = |r: &ContainerRequest| serde_json::to_value(r).unwrap().as_object().unwrap().len();
    // `resources` is ten fields of the document in place of one.
    assert_eq!(doc(&full()).as_object().unwrap().len(), of(&full()) + 9);
}

#[test]
fn what_was_not_asked_for_is_absent() {
    let plain = ContainerRequest::default();
    assert_eq!(doc(&plain), json!({"network": "bridge", "restart": "no"}));
}
